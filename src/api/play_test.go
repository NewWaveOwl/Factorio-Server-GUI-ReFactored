package api

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/OpenFactorioServerManager/factorio-server-manager/factorio"
)

func TestPlayPermissions(t *testing.T) {
	for _, op := range []string{"memory", "start_all", "stop_all"} {
		a := playAction{Action: op}
		if a.allowed(false) || !a.allowed(true) {
			t.Fatal(op)
		}
	}
	for _, op := range []string{"create", "preview", "settings", "start", "stop"} {
		if !(playAction{Action: op}).allowed(false) {
			t.Fatal(op)
		}
	}
	if (playAction{Action: "wipe"}).allowed(true) {
		t.Fatal("unknown action")
	}
}
func TestPlaySettingsPreserveSecrets(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "settings.json")
	s := &factorio.Server{Paths: factorio.InstancePaths{SavesDir: dir, SettingsFile: path}}
	if err := os.WriteFile(path, []byte(`{"token":"sentinel","game_password":"private","visibility":{"public":false}}`), 0600); err != nil {
		t.Fatal(err)
	}
	r := &gameRules{MaxPlayers: 8, Slots: 6, Interval: 5, AutoPause: true}
	if err := updateRules(s, r); err != nil {
		t.Fatal(err)
	}
	data, _ := json.Marshal(viewOf(s))
	if strings.Contains(string(data), "sentinel") || strings.Contains(string(data), "private") || strings.Contains(string(data), "settings.json") {
		t.Fatal("leaked server data")
	}
	if s.Settings["token"] != "sentinel" || viewOf(s).Rules.MaxPlayers != 8 {
		t.Fatal("incorrect merge")
	}
	r.Interval = 0
	if updateRules(s, r) == nil {
		t.Fatal("invalid interval")
	}
}
