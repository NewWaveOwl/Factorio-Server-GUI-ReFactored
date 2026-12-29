package factorio

import (
	"errors"
	"log"
	"os"
	"regexp"
	"sync"
	"time"
)

var saveWaiters sync.Map
var saveCompleted = regexp.MustCompile(`^\s*[0-9.]+ Info AppManagerStates\.cpp:[0-9]+: Saving finished\s*$`)

// A console-wide CTRL+C can stop every instance. Use only this game's RCON
// connection and leave it running if the save cannot be confirmed.
func (server *Server) Stop() error {
	if !server.reserve() {
		return errors.New("server is busy")
	}
	defer server.release()
	rc := server.Rcon
	if !server.GetRunning() || !server.RconConnected || rc == nil {
		return errors.New("wait for RCON before stopping")
	}
	done := make(chan struct{}, 1)
	saveWaiters.Store(server, done)
	defer saveWaiters.Delete(server)
	if _, err := rc.Write("/server-save"); err != nil {
		return err
	}
	select {
	case <-done:
		if server.Rcon != rc || !server.GetRunning() {
			return errors.New("game changed during save")
		}
		_, err := rc.Write("/quit")
		return err
	case <-time.After(90 * time.Second):
		return errors.New("save not confirmed, shutdown cancelled")
	}
}

func (server *Server) checkProcessHealth(text string) {
	if !saveCompleted.MatchString(text) {
		return
	}
	if waiter, ok := saveWaiters.Load(server); ok {
		select {
		case waiter.(chan struct{}) <- struct{}{}:
		default:
		}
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
