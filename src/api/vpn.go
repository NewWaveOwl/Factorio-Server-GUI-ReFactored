package api

import (
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
)

type vpnPolicy struct {
	Adapter string `json:"adapter"`
	Network string `json:"network"`
	Mode    string `json:"mode"`
}

type adapterState struct {
	Name      string   `json:"name"`
	Up        bool     `json:"up"`
	Addresses []string `json:"addresses"`
}

func adapters() []adapterState {
	result := []adapterState{}
	interfaces, _ := net.Interfaces()
	for _, nic := range interfaces {
		if nic.Flags&net.FlagLoopback != 0 {
			continue
		}
		state := adapterState{Name: nic.Name, Up: nic.Flags&net.FlagUp != 0, Addresses: []string{}}
		addrs, _ := nic.Addrs()
		for _, a := range addrs {
			if p, err := netip.ParsePrefix(a.String()); err == nil && p.Addr().Is4() && p.Addr().IsGlobalUnicast() {
				state.Addresses = append(state.Addresses, p.Addr().String())
			}
		}
		result = append(result, state)
	}
	return result
}

func (p vpnPolicy) validate() error {
	if p.Mode != "private" && p.Mode != "admins" && p.Mode != "everyone" {
		return errors.New("unknown access mode")
	}
	if strings.TrimSpace(p.Adapter) == "" {
		return errors.New("select a VPN adapter")
	}
	prefix, err := netip.ParsePrefix(p.Network)
	if err != nil || !prefix.Addr().Is4() || prefix.Bits() < 8 || prefix != prefix.Masked() {
		return errors.New("enter an IPv4 network in CIDR format, /8 or narrower")
	}
	return nil
}

// Check both ends of the actual connection. A peer prefix alone cannot establish VPN access.
func (p vpnPolicy) matches(peer, local net.IP, states []adapterState) bool {
	if p.Mode == "private" || p.validate() != nil {
		return false
	}
	_, network, _ := net.ParseCIDR(p.Network)
	if !network.Contains(peer) {
		return false
	}
	for _, s := range states {
		if s.Up && s.Name == p.Adapter {
			for _, addr := range s.Addresses {
				if local.Equal(net.ParseIP(addr)) {
					return true
				}
			}
		}
	}
	return false
}

type playRoom struct {
	interfaces func() []adapterState
	file       string
	trusted    net.IP
	mu         sync.RWMutex
	policy     vpnPolicy
	actions    sync.Mutex
}

func newRoom(dir string, trusted net.IP) (*playRoom, error) {
	room := &playRoom{file: filepath.Join(dir, "vpn-access.json"), trusted: trusted, policy: vpnPolicy{"Radmin VPN", "26.0.0.0/8", "private"}, interfaces: adapters}
	raw, err := os.ReadFile(room.file)
	if os.IsNotExist(err) {
		return room, nil
	}
	if err != nil {
		return nil, err
	}
	if err = json.Unmarshal(raw, &room.policy); err != nil {
		return nil, err
	}
	return room, room.policy.validate()
}

func (room *playRoom) setPolicy(p vpnPolicy) error {
	if err := p.validate(); err != nil {
		return err
	}
	room.mu.Lock()
	defer room.mu.Unlock()
	if err := os.MkdirAll(filepath.Dir(room.file), 0700); err != nil {
		return err
	}
	raw, _ := json.MarshalIndent(p, "", "  ")
	if err := os.WriteFile(room.file+".new", raw, 0600); err != nil {
		return err
	}
	if err := os.Rename(room.file+".new", room.file); err != nil {
		return err
	}
	room.policy = p
	return nil
}

func (room *playRoom) current() vpnPolicy {
	room.mu.RLock()
	defer room.mu.RUnlock()
	return room.policy
}

func isAdmin(r *http.Request) bool {
	session, err := sessionStore.Get(r, sessionCookieName)
	if err != nil {
		return false
	}
	name, _ := session.Values["username"].(string)
	if name == "" {
		return false
	}
	user, err := auth.getUser(name)
	return err == nil && user.Role == "admin"
}

func writeJSON(w http.ResponseWriter, data interface{}) {
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(data)
}

func readPlayRequest(w http.ResponseWriter, r *http.Request, dst interface{}) error {
	dec := json.NewDecoder(http.MaxBytesReader(w, r.Body, 32<<10))
	dec.DisallowUnknownFields()
	if err := dec.Decode(dst); err != nil {
		return err
	}
	if dec.Decode(new(interface{})) != io.EOF {
		return errors.New("unexpected data")
	}
	return nil
}

func sameSiteWrite(r *http.Request) bool {
	if r.Header.Get("X-FSM-Play") != "1" {
		return false
	}
	if origin := r.Header.Get("Origin"); origin != "" {
		u, err := url.Parse(origin)
		if err != nil || !strings.EqualFold(u.Host, r.Host) || (u.Scheme != "http" && u.Scheme != "https") {
			return false
		}
	}
	return true
}

// VPN guests get an explicit route list, never the privileged router or WebSocket.
func (room *playRoom) handler(legacy http.Handler, controls func(http.ResponseWriter, *http.Request, bool)) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		peer, _, _ := net.SplitHostPort(r.RemoteAddr)
		ip := net.ParseIP(peer)
		trusted := ip.IsLoopback() || (room.trusted != nil && room.trusted.Equal(ip))
		p := room.current()
		path := r.URL.Path
		play := path == "/play" || strings.HasPrefix(path, "/api/play/")
		if !play && (trusted || (room.trusted == nil && p.Mode == "private")) {
			legacy.ServeHTTP(w, r)
			return
		}
		local, _ := r.Context().Value(http.LocalAddrContextKey).(*net.TCPAddr)
		states := room.interfaces()
		vpn := local != nil && p.matches(ip, local.IP, states)
		if !trusted && !vpn && !(room.trusted == nil && p.Mode == "private" && play) {
			http.Error(w, "Forbidden", 403)
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("X-Frame-Options", "DENY")
		if r.Method == "GET" {
			switch path {
			case "/":
				http.Redirect(w, r, "/play", http.StatusSeeOther)
				return
			case "/play":
				http.ServeFile(w, r, "./app/play.html")
				return
			case "/play.js", "/play.css", "/favicon.ico":
				http.ServeFile(w, r, "./app"+path)
				return
			}
		} else if r.Method != "POST" || !sameSiteWrite(r) {
			http.Error(w, "Forbidden", 403)
			return
		}
		route := r.Method + " " + path
		if route == "POST /api/play/login" {
			r.Body = http.MaxBytesReader(w, r.Body, 4096)
			LoginUser(w, r)
			return
		}
		if route == "POST /api/play/logout" {
			LogoutUser(w, r)
			return
		}
		admin := isAdmin(r)
		owner := admin && trusted
		canPlay := admin || (vpn && p.Mode == "everyone")
		switch route {
		case "GET /api/play/session":
			result := map[string]interface{}{"admin": admin, "owner": owner, "can_play": canPlay}
			if admin {
				result["admin_ip_configured"] = room.trusted != nil
			}
			if canPlay {
				status := adapterState{Name: p.Adapter, Addresses: []string{}}
				for _, s := range states {
					if s.Name == p.Adapter {
						status = s
					}
				}
				result["vpn"] = status
			}
			if owner {
				result["policy"] = p
				result["adapters"] = states
			}
			writeJSON(w, result)
		case "POST /api/play/access":
			if !owner {
				http.Error(w, "Trusted administrator required", 403)
				return
			}
			var next vpnPolicy
			if readPlayRequest(w, r, &next) != nil || next.validate() != nil {
				http.Error(w, "Check adapter, access mode and IPv4 network", 400)
				return
			}
			if next.Mode != "private" {
				ready := false
				for _, s := range states {
					if s.Name == next.Adapter && s.Up && len(s.Addresses) > 0 {
						ready = true
					}
				}
				if !ready || room.trusted == nil {
					http.Error(w, "Sharing requires FSM_ADMIN_IP and an active adapter with an IPv4 address", 409)
					return
				}
			}
			if err := room.setPolicy(next); err != nil {
				http.Error(w, "Could not save access policy", 500)
				return
			}
			writeJSON(w, next)
		case "GET /api/play/servers", "POST /api/play/action":
			if !canPlay {
				http.Error(w, "Administrator login required", 403)
				return
			}
			if controls == nil {
				http.NotFound(w, r)
				return
			}
			controls(w, r, admin)
		default:
			http.Error(w, "Forbidden", 403)
		}
	})
}

func WithPlayRoom(legacy http.Handler, dir string, trusted net.IP) (http.Handler, error) {
	room, err := newRoom(dir, trusted)
	if err != nil {
		return nil, err
	}
	return room.handler(legacy, room.controls), nil
}
