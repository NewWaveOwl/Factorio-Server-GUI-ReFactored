package main

import (
	"net"
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestDashboardAccess(t *testing.T) {
	next := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusNoContent)
	})
	allowed := net.ParseIP("192.0.2.3")
	for _, tc := range []struct {
		peer string
		ip   net.IP
		want int
	}{
		{"192.0.2.3:1234", allowed, 204},
		{"127.0.0.1:1234", allowed, 204},
		{"[::1]:1234", allowed, 204},
		{"192.0.2.4:1234", allowed, 403},
		{"invalid", allowed, 403},
		{"192.0.2.4:1234", nil, 204},
	} {
		req := httptest.NewRequest("GET", "/ws", nil)
		req.RemoteAddr = tc.peer
		req.Header.Set("X-Forwarded-For", allowed.String())
		resp := httptest.NewRecorder()
		dashboardAccess(next, tc.ip).ServeHTTP(resp, req)
		if resp.Code != tc.want {
			t.Errorf("peer %s, allowed %v: got %d, want %d", tc.peer, tc.ip, resp.Code, tc.want)
		}
	}
}
