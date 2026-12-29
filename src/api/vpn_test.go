package api

import (
	"context"
	"github.com/gorilla/sessions"
	"net"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestVPNGuestRoutes(t *testing.T) {
	old := sessionStore
	sessionStore = sessions.NewCookieStore([]byte("test session key for httptest only"))
	defer func() { sessionStore = old }()
	room, _ := newRoom(t.TempDir(), net.ParseIP("192.0.2.3"))
	room.interfaces = func() []adapterState {
		return []adapterState{{"Test VPN", true, []string{"100.64.0.1"}}}
	}
	h := room.handler(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { t.Fatal("guest reached manager") }),
		func(w http.ResponseWriter, r *http.Request, admin bool) {
			if admin {
				t.Fatal("guest received admin privileges")
			}
			w.WriteHeader(204)
		})
	for _, tc := range []struct {
		mode, method, path string
		want               int
	}{
		{"private", "GET", "/api/play/session", 403},
		{"admins", "GET", "/api/play/session", 200},
		{"admins", "GET", "/api/play/servers", 403},
		{"admins", "POST", "/api/play/action", 403},
		{"everyone", "GET", "/api/play/servers", 204},
		{"everyone", "POST", "/api/play/action", 204},
		{"everyone", "POST", "/api/play/access", 403},
		{"everyone", "GET", "/api/servers/1/settings", 403},
		{"everyone", "GET", "/ws", 403},
		{"everyone", "POST", "/api/user/add", 403},
		{"private", "GET", "/api/play/servers", 403},
	} {
		if err := room.setPolicy(vpnPolicy{"Test VPN", "100.64.0.0/10", tc.mode}); err != nil {
			t.Fatal(err)
		}
		req := httptest.NewRequest(tc.method, tc.path, strings.NewReader("{}"))
		req = req.WithContext(context.WithValue(req.Context(), http.LocalAddrContextKey, &net.TCPAddr{IP: net.ParseIP("100.64.0.1")}))
		req.RemoteAddr = "100.64.0.2:4567"
		req.Header.Set("X-FSM-Play", "1")
		w := httptest.NewRecorder()
		h.ServeHTTP(w, req)
		if w.Code != tc.want {
			t.Errorf("%+v returned %d", tc, w.Code)
		}
	}
}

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
