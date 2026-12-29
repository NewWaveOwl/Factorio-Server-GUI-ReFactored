package factorio

import (
	"testing"

	"github.com/OpenFactorioServerManager/rcon"
)

const (
	loaded   = `3.00 Loading map C:\saves\Factory 2.zip: 12345 bytes.`
	started  = `4.21 Info AppManager.cpp:437: Saving game as C:\saves\Factory 2.zip`
	autosave = "4.20 Info AppManager.cpp:313: Saving to _autosave1 (blocking)."
	saved    = "4.22 Info AppManagerStates.cpp:2146: Saving finished"
)

func TestOverlappingWindowsSaves(t *testing.T) {
	var a, b saveTracker
	a.observe(loaded)
	a.observe(autosave)
	writes := 0
	write := func(string) (int, error) {
		writes++
		return writes, nil
	}
	_, done, err := a.request("/server-save", write)
	if err != nil {
		t.Fatal(err)
	}
	if _, _, err := a.request("/save other", write); err == nil || writes != 1 {
		t.Fatal("dispatched competing manual save")
	}
	a.observe(saved) // already-running autosave
	a.observe(autosave)
	a.observe(saved)
	a.observe("4.20 [CHAT] user: " + started)
	a.observe(saved)
	a.observe(`4.21 Info AppManager.cpp:437: Saving game as C:\saves\other.zip`)
	a.observe(saved)
	b.observe(started)
	b.observe(saved)
	a.observe(started)
	a.observe("4.22 [CHAT] user: " + saved)
	if len(done) != 0 {
		t.Fatal("unexpected save confirmation")
	}
	a.observe(saved)
	if len(done) != 1 || <-done != nil {
		t.Fatal("missing confirmation")
	}
	_, done, err = a.request("/server-save", write)
	if err != nil {
		t.Fatal(err)
	}
	a.observe(started)
	a.observe(autosave)
	a.observe(saved)
	if len(done) != 1 || <-done == nil {
		t.Fatal("ambiguous completion must cancel shutdown")
	}
	a.observe(saved)
	a.observe(autosave)
	_, done, err = a.request("/server-save", write)
	if err != nil {
		t.Fatal(err)
	}
	a.observe(started)
	a.observe(saved)
	if len(done) != 1 || <-done == nil {
		t.Fatal("old autosave could finish after the requested save started")
	}
}

func TestWindowsSaveCommandsRespectReservation(t *testing.T) {
	s := &Server{Running: true, RconConnected: true, Rcon: &rcon.RemoteConsole{}, saves: &saveTracker{}}
	s.saves.observe(loaded)
	if !s.reserve() {
		t.Fatal("could not reserve game")
	}
	defer s.release()
	for _, command := range []string{"/server-save", " /SAVE name", "/server-save other"} {
		if _, err := s.ConsoleCommand(command); err == nil || err.Error() != "server is busy" {
			t.Errorf("%q bypassed the save guard: %v", command, err)
		}
	}
	if err := s.Stop(); err == nil || err.Error() != "server is busy" {
		t.Fatal("stop bypassed an active save")
	}
}
