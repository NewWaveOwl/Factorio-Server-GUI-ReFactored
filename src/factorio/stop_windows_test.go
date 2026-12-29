package factorio

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/OpenFactorioServerManager/rcon"
	"github.com/stretchr/testify/require"
)

const (
	loaded   = `3.00 Loading map C:\saves\Factory 2.zip: 12345 bytes.`
	started  = `4.21 Info AppManager.cpp:437: Saving game as C:\saves\Factory 2.zip`
	autosave = "4.20 Info AppManager.cpp:313: Saving to _autosave1 (blocking)."
	saved    = "4.22 Info AppManagerStates.cpp:2146: Saving finished"
)

type testSaveConsole struct {
	writes  int
	command string
}

func (c *testSaveConsole) Write(command string) (int, error) {
	c.writes++
	c.command = command
	return c.writes, nil
}

func (c *testSaveConsole) startLine(world string) string {
	target := world
	if name := strings.TrimPrefix(c.command, "/server-save "); name != c.command {
		target = filepath.Join(filepath.Dir(world), name)
	}
	return "4.21 Info AppManager.cpp:437: Saving game as " + target
}

func TestWindowsRecoveryEventOrder(t *testing.T) {
	for _, order := range []string{"ack then delayed cycle", "start then ack", "complete then ack"} {
		t.Run(order, func(t *testing.T) {
			world := filepath.Join(t.TempDir(), "Factory 2.zip")
			tracker := &saveTracker{loaded: world}
			rc := &testSaveConsole{}
			oldID, old, err := tracker.request("/server-save", rc)
			if err != nil {
				t.Fatal(err)
			}
			staleStart := rc.startLine(world)
			tracker.abandon(old)
			id, done, err := tracker.request("/server-save", rc)
			if err != nil {
				t.Fatal(err)
			}
			ack := func() { tracker.reply(rc, id, "Saving the map\n") }
			pending := func() {
				t.Helper()
				if len(done) != 0 {
					t.Fatal("retry resolved without both its own save cycle and acknowledgment")
				}
			}
			tracker.reply(rc, oldID, "Saving the map")
			if order == "ack then delayed cycle" {
				ack()
				tracker.observe(staleStart)
				tracker.observe(saved)
				pending()
			}
			tracker.observe(rc.startLine(world))
			if order == "start then ack" {
				ack()
			}
			pending()
			tracker.observe(saved)
			if order == "complete then ack" {
				pending()
				ack()
			}
			if len(done) != 1 || <-done != nil {
				t.Fatal("missing confirmation for the retry")
			}
		})
	}
}

func TestWindowsRecoveryPublication(t *testing.T) {
	dir := t.TempDir()
	world := filepath.Join(dir, "Factory 2.zip")
	require.NoError(t, os.WriteFile(world, []byte("original"), 0600))
	tracker := &saveTracker{loaded: world, recovery: true}
	rc := &testSaveConsole{}
	_, old, err := tracker.request("/server-save", rc)
	require.NoError(t, err)
	oldPath := tracker.target
	oldStart := rc.startLine(world)
	tracker.abandon(old)

	id, done, err := tracker.request("/server-save", rc)
	require.NoError(t, err)
	require.NotEqual(t, oldPath, tracker.target)
	require.NotEqual(t, world, tracker.target)
	tracker.reply(rc, id, "Saving the map")
	tracker.observe(oldStart)
	tracker.observe(saved)
	require.Empty(t, done)
	tracker.observe(rc.startLine(world))
	tracker.observe(saved)
	require.Len(t, done, 1)
	require.NoError(t, <-done)

	require.Error(t, tracker.publish())
	require.NoError(t, os.WriteFile(tracker.target, []byte("invalid"), 0600))
	require.Error(t, tracker.publish())
	data, err := os.ReadFile(world)
	require.NoError(t, err)
	require.Equal(t, "original", string(data))

	valid, err := os.ReadFile("../factorio_testfiles/test_1_1.zip")
	require.NoError(t, err)
	require.NoError(t, os.WriteFile(tracker.target, valid, 0600))
	require.NoError(t, tracker.publish())
	data, err = os.ReadFile(world)
	require.NoError(t, err)
	require.Equal(t, valid, data)
	_, err = os.Stat(filepath.Dir(tracker.target))
	require.True(t, os.IsNotExist(err))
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
	world := filepath.Join(t.TempDir(), "Factory 2.zip")
	tracker := &saveTracker{loaded: world}
	rc := &testSaveConsole{}
	_, old, err := tracker.request("/server-save", rc)
	if err != nil {
		t.Fatal(err)
	}
	tracker.observe(rc.startLine(world))
	tracker.abandon(old)
	id, retry, err := tracker.request("/server-save", rc)
	if err != nil {
		t.Fatal(err)
	}
	tracker.reply(rc, id, "Saving the map")
	tracker.observe(rc.startLine(world))
	tracker.observe(saved)
	if len(retry) != 1 || <-retry == nil {
		t.Fatal("ambiguous finish could confirm the retry")
	}
	nextID, next, err := tracker.request("/server-save", rc)
	if err != nil {
		t.Fatal(err)
	}
	tracker.reply(rc, nextID, "Saving the map")
	tracker.observe(rc.startLine(world))
	tracker.observe(saved)
	if len(next) != 1 || <-next != nil {
		t.Fatal("missing finish permanently blocked later saves")
	}
}

func TestWindowsSaveRecovery(t *testing.T) {
	const failed = "4.21 Error ParallelScenarioSaver.cpp:158: Saving scenario failed: cannot write package"
	for _, reason := range []string{"rejected", "failed", "no start", "no finish"} {
		t.Run(reason, func(t *testing.T) {
			world := filepath.Join(t.TempDir(), "Factory 2.zip")
			tracker := &saveTracker{loaded: world}
			rc := &testSaveConsole{}
			if _, _, err := tracker.request("/SAVE test", rc); err == nil || rc.writes != 0 {
				t.Fatal("invalid command should fail without waiting for a log entry")
			}
			oldID, old, err := tracker.request("/server-save", rc)
			if err != nil {
				t.Fatal(err)
			}
			oldStart := rc.startLine(world)
			switch reason {
			case "rejected":
				tracker.reply(rc, oldID, "Failed to save the map\n")
			case "failed":
				tracker.observe(oldStart)
				tracker.observe(failed)
			case "no start":
				tracker.abandon(old)
			case "no finish":
				tracker.observe(oldStart)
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
				tracker.observe(oldStart)
			}
			tracker.observe(saved)
			tracker.reply(rc, id, "Saving the map\n")
			tracker.observe(saved)
			tracker.observe(rc.startLine(world))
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
