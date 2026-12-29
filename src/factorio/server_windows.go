package factorio

import (
	"errors"
	"log"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"
)

var mapLoaded = regexp.MustCompile(`^\s*[0-9.]+ Loading map (.+): [0-9]+ bytes\.$`)
var manualStarted = regexp.MustCompile(`^\s*[0-9.]+ Info AppManager\.cpp:[0-9]+: Saving game as (.+)$`)
var autoStarted = regexp.MustCompile(`^\s*[0-9.]+ Info AppManager\.cpp:[0-9]+: Saving to `)
var saveCompleted = regexp.MustCompile(`^\s*[0-9.]+ Info AppManagerStates\.cpp:[0-9]+: Saving finished\s*$`)

type saveTracker struct {
	mu      sync.Mutex
	loaded  string
	target  string
	active  int
	started bool
	done    chan error
}

// Hold the lock through Write so a fast response cannot race registration.
func (s *saveTracker) request(command string, write func(string) (int, error)) (int, <-chan error, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.done != nil {
		return 0, nil, errors.New("previous save still pending")
	}
	s.target = ""
	if strings.EqualFold(strings.TrimSpace(command), "/server-save") {
		if s.loaded == "" {
			return 0, nil, errors.New("cannot confirm the loaded map")
		}
		s.target = s.loaded
	}
	id, err := write(command)
	if err != nil {
		return 0, nil, err
	}
	s.started = false
	s.done = make(chan error, 1)
	return id, s.done, nil
}

func (s *saveTracker) observe(text string) {
	if !strings.Contains(text, "Loading map ") && !strings.Contains(text, "Saving ") {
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
		s.active++
		if s.done != nil {
			if s.active > 1 {
				s.done <- errors.New("overlapping saves, cannot confirm completion")
				s.done = nil
			} else if manual != nil {
				s.started = s.target == "" || strings.EqualFold(filepath.Clean(manual[1]), s.target)
			}
		}
		return
	}
	if s.active > 0 && saveCompleted.MatchString(text) {
		s.active--
		if s.done != nil && s.started {
			s.done <- nil
			s.done = nil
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
	id, done, err := server.saves.request(command, rc.Write)
	if err != nil {
		return 0, err
	}
	select {
	case err := <-done:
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
	case <-time.After(90 * time.Second):
		// Keep tracking the late result so it cannot confirm a subsequent request.
		return 0, errors.New("save not confirmed, shutdown cancelled")
	}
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
