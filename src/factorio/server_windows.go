package factorio

import (
	"errors"
	"log"
	"net"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/OpenFactorioServerManager/rcon"
)

var mapLoaded = regexp.MustCompile(`^\s*[0-9.]+ Loading map (.+): [0-9]+ bytes\.$`)
var manualStarted = regexp.MustCompile(`^\s*[0-9.]+ Info AppManager\.cpp:[0-9]+: Saving game as (.+)$`)
var autoStarted = regexp.MustCompile(`^\s*[0-9.]+ Info AppManager\.cpp:[0-9]+: Saving to `)
var saveCompleted = regexp.MustCompile(`^\s*[0-9.]+ Info AppManagerStates\.cpp:[0-9]+: Saving finished\s*$`)
var saveFailed = regexp.MustCompile(`^\s*[0-9.]+ (?:Error|Info) (?:ParallelScenarioSaver|AppManagerStates|AppManager|ScenarioSaver)\.cpp:[0-9]+: (?:Saving (?:scenario |map |game )?failed|Failed to save)\b`)

type saveWriter interface {
	Write(string) (int, error)
}

type saveTracker struct {
	mu         sync.Mutex
	loaded     string
	target     string
	active     int
	started    bool
	id         int
	console    saveWriter
	awaitAck   bool
	unfinished bool
	done       chan error
}

// One reader per connection drains replies, including watchdog and console
// traffic. Only a rejection for the current save can terminate its waiter.
func (s *saveTracker) readReplies(rc *rcon.RemoteConsole) {
	for {
		reply, id, err := rc.Read()
		if err != nil {
			if e, ok := err.(net.Error); ok && e.Timeout() {
				continue
			}
			return
		}
		s.reply(rc, id, reply)
	}
}

func (s *saveTracker) reply(rc saveWriter, id int, reply string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.done == nil || rc != s.console || id != s.id {
		return
	}
	reply = strings.TrimSpace(reply)
	if strings.HasPrefix(reply, "Unknown command") || strings.HasPrefix(reply, "Failed to save") ||
		strings.HasPrefix(reply, "Cannot save") || strings.HasPrefix(reply, "Usage:") {
		if s.started {
			s.active--
		}
		s.finish(errors.New("Factorio rejected the save command"))
	} else if reply == "Saving the map" || strings.HasPrefix(reply, "Saving map to ") {
		s.awaitAck = false
	}
}

// Called with mu held. The buffered channel belongs to just this request.
func (s *saveTracker) finish(err error) {
	s.done <- err
	s.done = nil
	s.started = false
	s.console = nil
}

func (s *saveTracker) abandon(done <-chan error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.done == done && s.done != nil {
		// A timed-out command may still emit a start and finish. On retry,
		// require the new command's own RCON acceptance before a fresh start.
		s.awaitAck = true
		s.unfinished = s.unfinished || s.active > 0
		s.active = 0
		s.finish(errors.New("save not confirmed, shutdown cancelled"))
	}
}

// Hold the lock through Write so a fast response cannot race registration.
func (s *saveTracker) request(command string, rc saveWriter) (int, <-chan error, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.done != nil {
		return 0, nil, errors.New("previous save still pending")
	}
	command = strings.TrimSpace(command)
	fields := strings.Fields(command)
	if len(fields) == 0 || (fields[0] != "/save" && fields[0] != "/server-save") {
		return 0, nil, errors.New("use lowercase /save or /server-save")
	}
	if s.loaded == "" {
		return 0, nil, errors.New("cannot confirm the loaded map")
	}
	s.target = s.loaded
	if name := strings.TrimSpace(command[len(fields[0]):]); name != "" {
		s.target = filepath.Join(filepath.Dir(s.loaded), name)
	}
	id, err := rc.Write(command)
	if err != nil {
		return 0, nil, err
	}
	s.id, s.console = id, rc
	s.started = false
	s.done = make(chan error, 1)
	return id, s.done, nil
}

func (s *saveTracker) observe(text string) {
	if !strings.Contains(text, "Loading map ") && !strings.Contains(text, "Saving ") && !strings.Contains(text, "Failed to save") {
		return
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if match := mapLoaded.FindStringSubmatch(text); match != nil {
		s.loaded = filepath.Clean(match[1])
		return
	}
	// Both autosaves and manual saves end with the same line. Track starts
	// even before a request, and never assign an ambiguous finish to it.
	manual := manualStarted.FindStringSubmatch(text)
	if manual != nil || autoStarted.MatchString(text) {
		// A missing finish from before a timeout makes this cycle ambiguous.
		// Discard it once, without carrying a phantom active save forever.
		ambiguous := s.unfinished || s.active > 0
		s.unfinished = false
		s.active++
		if s.done != nil {
			if ambiguous {
				s.finish(errors.New("overlapping saves, cannot confirm completion"))
			} else if manual != nil && !s.awaitAck {
				s.started = strings.EqualFold(filepath.Clean(manual[1]), s.target)
			}
		}
		return
	}
	if saveFailed.MatchString(text) {
		s.unfinished = false
		if s.active > 0 {
			s.active--
		}
		if s.done != nil {
			s.finish(errors.New("Factorio reported a save failure"))
		}
	} else if saveCompleted.MatchString(text) {
		s.unfinished = false
		if s.active > 0 {
			s.active--
		}
		if s.done != nil && s.started {
			s.finish(nil)
		}
	}
}

// A console-wide CTRL+C can stop every instance. Use only this game's RCON
// connection and leave it running if the save cannot be confirmed.
func (server *Server) Stop() error {
	_, err := server.save("/server-save", true)
	return err
}

func (server *Server) manualSave(command string) (int, error) {
	return server.save(command, false)
}

func (server *Server) save(command string, quit bool) (int, error) {
	if !server.reserve() {
		return 0, errors.New("server is busy")
	}
	defer server.release()
	rc := server.Rcon
	if !server.GetRunning() || !server.RconConnected || rc == nil || server.saves == nil {
		return 0, errors.New("wait for RCON before saving")
	}
	tracker := server.saves
	id, done, err := tracker.request(command, rc)
	if err != nil {
		return 0, err
	}
	timer := time.AfterFunc(90*time.Second, func() { tracker.abandon(done) })
	defer timer.Stop()
	err = <-done
	if err != nil {
		return 0, err
	}
	if server.Rcon != rc || !server.RconConnected || !server.GetRunning() {
		return 0, errors.New("game changed during save")
	}
	if quit {
		_, err = rc.Write("/quit")
	}
	return id, err
}

func (server *Server) Kill() error {
	err := server.Cmd.Process.Signal(os.Kill)
	if err != nil {
		if err.Error() == "os: process already finished" {
			server.SetRunning(false)
			return err
		}
		log.Printf("Error sending SIGKILL to Factorio process: %s", err)
		return err
	}
	server.SetRunning(false)
	log.Println("Sent SIGKILL to Factorio process. Factorio forced to exit.")

	return nil
}
