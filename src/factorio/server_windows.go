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
	mu          sync.Mutex
	loaded      string
	target      string
	destination string
	recovery    bool
	active      int
	started     bool
	completed   bool
	id          int
	console     saveWriter
	awaitAck    bool
	unfinished  bool
	done        chan error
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
		if s.completed {
			s.finish(nil)
		}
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
		// A whole old cycle can arrive after a new RCON acknowledgment.
		// Never reuse a log target for the remainder of this process.
		s.recovery = true
		s.unfinished = s.unfinished || s.active > 0
		s.active = 0
		s.finish(errors.New("save not confirmed, shutdown cancelled"))
	}
}

// Factorio includes the requested path in its start line but omits the RCON ID.
// Keep recovery saves out of the world list and on the destination volume.
func (s *saveTracker) stage(verb, name string) (string, error) {
	if name == "" {
		name = filepath.Base(s.loaded)
	} else if !strings.EqualFold(filepath.Ext(name), ".zip") {
		name += ".zip"
	}
	if _, err := ValidateSaveName(name); err != nil || strings.ContainsAny(name, ":*?\"<>|\x00\r\n") {
		return "", errors.New("invalid recovery save name")
	}
	dir := filepath.Dir(s.loaded)
	temp, err := os.MkdirTemp(dir, ".fsm-save-")
	if err != nil {
		return "", err
	}
	s.destination = filepath.Join(dir, name)
	s.target = filepath.Join(temp, name)
	return verb + " " + filepath.Base(temp) + "/" + name, nil
}

// The caller holds the server reservation through publication and /quit.
// Never remove an unconfirmed ZIP: the engine may still be writing to it.
func (s *saveTracker) publish() error {
	if s.destination == "" {
		return nil
	}
	info, err := os.Lstat(s.target)
	if err != nil || !info.Mode().IsRegular() {
		return errors.New("recovery save is missing")
	}
	level, err := OpenArchiveFile(s.target, "level-init.dat", "level.dat")
	if err != nil {
		return errors.New("recovery save has no readable Factorio level")
	}
	if err := level.Close(); err != nil {
		return err
	}
	if err := os.Rename(s.target, s.destination); err != nil {
		return err
	}
	if err := os.Remove(filepath.Dir(s.target)); err != nil {
		log.Printf("Could not remove empty recovery directory: %v", err)
	}
	return nil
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
	name := strings.TrimSpace(command[len(fields[0]):])
	s.target, s.destination = s.loaded, ""
	if s.recovery {
		var err error
		command, err = s.stage(fields[0], name)
		if err != nil {
			return 0, nil, err
		}
	} else if name != "" {
		s.target = filepath.Join(filepath.Dir(s.loaded), name)
	}
	id, err := rc.Write(command)
	if err != nil {
		if s.destination != "" {
			_ = os.Remove(filepath.Dir(s.target)) // only succeeds if empty
		}
		return 0, nil, err
	}
	s.id, s.console = id, rc
	s.started, s.completed = false, false
	s.awaitAck = s.recovery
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
			} else if manual != nil && !s.completed {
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
			s.started = false
			s.completed = true
			if !s.awaitAck {
				s.finish(nil)
			}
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
	if server.Rcon != rc || !server.RconConnected || !server.GetRunning() || server.saves != tracker {
		return 0, errors.New("game changed during save")
	}
	if err := tracker.publish(); err != nil {
		return 0, err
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
