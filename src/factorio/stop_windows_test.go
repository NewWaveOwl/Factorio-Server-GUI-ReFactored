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

type testSaveConsole struct{ writes int }

func (c *testSaveConsole) Write(string) (int, error) {
	c.writes++
	return c.writes, nil
}

func TestOverlappingWindowsSaves(t *testing.T) {
	var a, b saveTracker
	a.observe(loaded)
	a.observe(autosave)
	rc := &testSaveConsole{}
	_, done, err := a.request("/server-save", rc)
	if err != nil {
		t.Fatal(err)
	}
	if _, _, err := a.request("/save other", rc); err == nil || rc.writes != 1 {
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
	_, done, err = a.request("/server-save", rc)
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
	_, done, err = a.request("/server-save", rc)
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

func TestWindowsSaveLateFinishDuringRetry(t *testing.T) {
	var tracker saveTracker
	tracker.observe(loaded)
	rc := &testSaveConsole{}
	_, old, err := tracker.request("/server-save", rc)
	if err != nil {
		t.Fatal(err)
	}
	tracker.observe(started)
	tracker.abandon(old)
	id, retry, err := tracker.request("/server-save", rc)
	if err != nil {
		t.Fatal(err)
	}
	tracker.reply(rc, id, "Saving the map")
	tracker.observe(started)
	tracker.observe(saved)
	if len(retry) != 1 || <-retry == nil {
		t.Fatal("ambiguous finish could confirm the retry")
	}
	_, next, err := tracker.request("/server-save", rc)
	if err != nil {
		t.Fatal(err)
	}
	tracker.observe(started)
	tracker.observe(saved)
	if len(next) != 1 || <-next != nil {
		t.Fatal("missing finish permanently blocked later saves")
	}
}

func TestWindowsSaveRecovery(t *testing.T) {
	const failed = "4.21 Error ParallelScenarioSaver.cpp:158: Saving scenario failed: cannot write package"
	for _, reason := range []string{"rejected", "failed", "no start", "no finish"} {
		t.Run(reason, func(t *testing.T) {
			var tracker saveTracker
			tracker.observe(loaded)
			rc := &testSaveConsole{}
			if _, _, err := tracker.request("/SAVE test", rc); err == nil || rc.writes != 0 {
				t.Fatal("invalid command should fail without waiting for a log entry")
			}
			oldID, old, err := tracker.request("/server-save", rc)
			if err != nil {
				t.Fatal(err)
			}
			switch reason {
			case "rejected":
				tracker.reply(rc, oldID, "Failed to save the map\n")
			case "failed":
				tracker.observe(started)
				tracker.observe(failed)
			case "no start":
				tracker.abandon(old)
			case "no finish":
				tracker.observe(started)
				tracker.abandon(old)
			}
			if len(old) != 1 || <-old == nil {
				t.Fatal("failed save did not release the waiter with an error")
			}

			id, done, err := tracker.request("/server-save", rc)
			if err != nil {
				t.Fatal(err)
			}
			tracker.abandon(old)
			tracker.reply(rc, oldID, "Failed to save the map")
			tracker.reply(&testSaveConsole{}, id, "Unknown command")
			if reason == "no start" {
				tracker.reply(rc, oldID, "Saving the map")
				tracker.observe(started)
			}
			tracker.observe(saved)
			tracker.reply(rc, id, "Saving the map\n")
			tracker.observe(saved)
			tracker.observe(started)
			tracker.observe("4.22 [CHAT] " + failed)
			if len(done) != 0 {
				t.Fatal("a stale result affected the retry")
			}
			tracker.observe(saved)
			if len(done) != 1 || <-done != nil {
				t.Fatal("new save did not complete")
			}
		})
	}
}
