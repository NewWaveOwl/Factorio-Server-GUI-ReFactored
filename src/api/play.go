package api

import (
	"encoding/json"
	"errors"
	"net/http"
	"os"
	"runtime"
	"strings"

	"github.com/OpenFactorioServerManager/factorio-server-manager/factorio"
)

// Do not expose raw Server or settings JSON here. They include host paths,
// credentials and private configuration that VPN players do not need.
type gameRules struct {
	MaxPlayers int  `json:"max_players"`
	AutoPause  bool `json:"auto_pause"`
	Interval   int  `json:"autosave_interval"`
	Slots      int  `json:"autosave_slots"`
	AFK        int  `json:"afk_autokick_interval"`
}
type gameView struct {
	ID        string          `json:"id"`
	Name      string          `json:"name"`
	Version   string          `json:"version"`
	Port      int             `json:"port"`
	BindIP    string          `json:"bind_ip"`
	Running   bool            `json:"running"`
	Ready     bool            `json:"ready"`
	MemoryMiB int             `json:"memory_mib"`
	Saves     []factorio.Save `json:"saves"`
	Selected  string          `json:"selected"`
	Rules     *gameRules      `json:"rules"`
}
type playAction struct {
	ID     string                 `json:"id"`
	Action string                 `json:"action"`
	Save   string                 `json:"save"`
	Saves  map[string]string      `json:"saves"`
	Rules  *gameRules             `json:"rules"`
	World  *factorio.WorldOptions `json:"world"`
	Memory *int                   `json:"memory_mib"`
}

func viewOf(s *factorio.Server) gameView {
	view := gameView{ID: s.ID, Name: s.Name, Version: s.VersionLabel, Port: s.Port, Running: s.GetRunning(), Ready: s.RconConnected, MemoryMiB: s.MemoryMiB, Selected: s.Savefile}
	view.BindIP = s.BindIP
	view.Saves, _ = factorio.ListSavesInDir(s.Paths.SavesDir)
	if raw, err := os.ReadFile(s.Paths.SettingsFile); err == nil {
		var rules gameRules
		if json.Unmarshal(raw, &rules) == nil {
			view.Rules = &rules
		}
	}
	return view
}

func updateRules(s *factorio.Server, rules *gameRules) error {
	if rules == nil || rules.MaxPlayers < 0 || rules.MaxPlayers > 65535 || rules.Interval < 1 || rules.Interval > 1440 || rules.Slots < 1 || rules.Slots > 100 || rules.AFK < 0 || rules.AFK > 10080 {
		return errors.New("check player, AFK and autosave limits")
	}
	if s.GetRunning() {
		return errors.New("stop this server before editing its settings")
	}
	path := s.Paths.SettingsFile
	raw, err := os.ReadFile(path)
	var current map[string]interface{}
	if err != nil || json.Unmarshal(raw, &current) != nil || current == nil {
		return errors.New("settings unavailable")
	}
	patch, _ := json.Marshal(rules)
	if err = json.Unmarshal(patch, &current); err != nil {
		return errors.New("invalid settings")
	}
	raw, err = json.MarshalIndent(current, "", "  ")
	if err != nil || os.WriteFile(path+".play", raw, 0600) != nil || os.Rename(path+".play", path) != nil {
		return errors.New("could not save settings")
	}
	s.Settings = current
	return nil
}

func power(m *factorio.ServerManager, s *factorio.Server, start bool, save string) error {
	if start == s.GetRunning() {
		return nil
	}
	if !start {
		return s.Stop()
	}
	if save == "" {
		save = s.Savefile
	}
	if save == "" || strings.HasPrefix(save, "Load Latest") {
		save = "Load Latest"
	} else {
		if _, err := factorio.FindSaveInDir(s.Paths.SavesDir, save); err != nil {
			return errors.New("select an existing save")
		}
	}
	old := s.Savefile
	s.Savefile = save
	if err := s.Start(); err != nil {
		s.Savefile = old
		return errors.New("launch failed, check saves, game version and memory cap")
	}
	if err := m.UpdateServer(s); err != nil {
		return errors.New("started but could not persist the selection")
	}
	return nil
}

func (a playAction) allowed(admin bool) bool {
	switch a.Action {
	case "start", "stop", "settings", "preview", "create":
		return true
	case "start_all", "stop_all", "memory":
		return admin
	}
	return false
}

func (room *playRoom) controls(w http.ResponseWriter, r *http.Request, admin bool) {
	m := factorio.GetServerManager()
	if m == nil {
		http.Error(w, "Manager unavailable", 503)
		return
	}
	if !room.actions.TryLock() {
		http.Error(w, "Another operation is in progress", 409)
		return
	}
	defer room.actions.Unlock()
	if r.Method == http.MethodGet {
		games := []gameView{}
		for _, s := range m.ListServers() {
			games = append(games, viewOf(s))
		}
		writeJSON(w, map[string]interface{}{"servers": games, "memory_supported": runtime.GOOS == "windows" && runtime.GOARCH != "386"})
		return
	}
	var a playAction
	if err := readPlayRequest(w, r, &a); err != nil {
		http.Error(w, "Invalid request fields", 400)
		return
	}
	if !a.allowed(admin) {
		http.Error(w, "Action not permitted", 403)
		return
	}
	if a.Action == "start_all" || a.Action == "stop_all" {
		failed := []string{}
		for _, s := range m.ListServers() {
			if err := power(m, s, a.Action == "start_all", a.Saves[s.ID]); err != nil {
				failed = append(failed, s.Name)
			}
		}
		writeJSON(w, map[string]interface{}{"failed": failed})
		return
	}
	s, ok := m.GetServer(a.ID)
	if !ok || a.ID == "" {
		http.Error(w, "Select a server", 404)
		return
	}
	var err error
	switch a.Action {
	case "start", "stop":
		err = power(m, s, a.Action == "start", a.Save)
	case "settings":
		err = updateRules(s, a.Rules)
	case "memory":
		if a.Memory == nil {
			http.Error(w, "Specify a memory limit", 400)
			return
		}
		err = m.SetMemory(s, *a.Memory)
	case "preview", "create":
		if a.World == nil {
			http.Error(w, "Specify world options", 400)
			return
		}
		var image []byte
		image, err = s.GenerateWorld(r.Context(), a.Save, *a.World, a.Action == "preview")
		if err == nil && a.Action == "preview" {
			w.Header().Set("Content-Type", "image/png")
			w.Write(image)
			return
		}
	}
	if err != nil {
		if a.Action == "stop" {
			http.Error(w, "Stop failed. Check RCON and confirm that the game saved.", 409)
			return
		}
		http.Error(w, err.Error(), 409)
		return
	}
	writeJSON(w, map[string]bool{"ok": true})
}
