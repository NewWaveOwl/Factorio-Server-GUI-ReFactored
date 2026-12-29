package api

import (
	"net"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestVPNPolicy(t *testing.T) {
	dir := t.TempDir()
	r, err := newRoom(dir, net.ParseIP("192.0.2.1"))
	if err != nil || r.current().Mode != "private" {
		t.Fatal("unsafe default", err)
	}
	p := vpnPolicy{"Test VPN", "100.64.0.0/10", "everyone"}
	if err = r.setPolicy(p); err != nil {
		t.Fatal(err)
	}
	reloaded, err := newRoom(dir, nil)
	if err != nil || reloaded.current() != p {
		t.Fatal("policy not persisted", err)
	}
	for _, tc := range []struct {
		peer, local string
		up, want    bool
	}{
		{"100.64.0.2", "100.64.0.1", true, true},
		{"100.64.0.2", "192.0.2.1", true, false},
		{"192.0.2.2", "100.64.0.1", true, false},
		{"100.64.0.2", "100.64.0.1", false, false},
	} {
		states := []adapterState{{"Test VPN", tc.up, []string{"100.64.0.1"}}}
		if got := p.matches(net.ParseIP(tc.peer), net.ParseIP(tc.local), states); got != tc.want {
			t.Error(tc)
		}
	}
	p.Network = "0.0.0.0/0"
	if r.setPolicy(p) == nil {
		t.Error("accepted world prefix")
	}
}
func TestPlayWriteOrigin(t *testing.T) {
	req := httptest.NewRequest("POST", "http://example.test/api/play/action", nil)
	if sameSiteWrite(req) {
		t.Fatal("missing marker")
	}
	req.Header.Set("X-FSM-Play", "1")
	req.Header.Set("Origin", "https://other.test")
	if sameSiteWrite(req) {
		t.Fatal("cross origin")
	}
	req.Header.Set("Origin", "http://example.test")
	if !sameSiteWrite(req) {
		t.Fatal("same origin")
	}
}
func TestRoomRejectsForeignPeer(t *testing.T) {
	room, _ := newRoom(t.TempDir(), net.ParseIP("192.0.2.1"))
	handler := room.handler(http.HandlerFunc(func(http.ResponseWriter, *http.Request) { t.Fatal("unexpected legacy access") }), nil)
	for _, path := range []string{"/play", "/api/play/session", "/api/servers", "/ws"} {
		req := httptest.NewRequest("GET", path, nil)
		req.RemoteAddr = "192.0.2.2:1234"
		req.Header.Set("X-Forwarded-For", "192.0.2.1")
		w := httptest.NewRecorder()
		handler.ServeHTTP(w, req)
		if w.Code != 403 {
			t.Error(path, w.Code)
		}
	}
}
