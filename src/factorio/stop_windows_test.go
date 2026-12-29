package factorio

import "testing"

func TestSaveNotificationIsScoped(t *testing.T) {
	a, b := &Server{}, &Server{}
	done := make(chan struct{}, 1)
	saveWaiters.Store(a, done)
	defer saveWaiters.Delete(a)
	const saved = "4.22 Info AppManagerStates.cpp:2146: Saving finished"
	b.checkProcessHealth(saved)
	a.checkProcessHealth("4.22 [CHAT] Saving finished")
	a.checkProcessHealth("4.22 [CHAT] user: " + saved)
	if len(done) != 0 {
		t.Fatal("unexpected save confirmation")
	}
	a.checkProcessHealth(saved)
	if len(done) != 1 {
		t.Fatal("missing confirmation")
	}
}
