// Package compatibility exercises the Go baseline in a separate test process.
// It never runs the legacy API tests' portal login or starts a game.
package compatibility

import (
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/OpenFactorioServerManager/factorio-server-manager/api"
	"github.com/OpenFactorioServerManager/factorio-server-manager/bootstrap"
	"github.com/OpenFactorioServerManager/factorio-server-manager/factorio"
	"github.com/glebarez/sqlite"
	"github.com/stretchr/testify/require"
	"golang.org/x/crypto/bcrypt"
	"gorm.io/gorm"
)

const saveTime = "2024-01-01T00:00:00Z"
const sentinel = "synthetic-private-value"

func writeJSON(t *testing.T, path string, value interface{}) {
	t.Helper()
	raw, err := json.Marshal(value)
	require.NoError(t, err)
	require.NoError(t, os.WriteFile(path, raw, 0600))
}

func serverRecord(t *testing.T, root, id, name string, port int) factorio.ServerRecord {
	t.Helper()
	dir := filepath.Join(root, "instances", id)
	paths := factorio.InstancePaths{
		Root: dir, SavesDir: filepath.Join(dir, "saves"), ModsDir: filepath.Join(dir, "mods"),
		SettingsFile: filepath.Join(dir, "server-settings.json"),
		BaseModDir:   filepath.Join(dir, "base"), VersionDir: filepath.Join(dir, "version"),
		ConfigFile: filepath.Join(dir, "config.ini"), ModPackDir: filepath.Join(dir, "packs"),
		BackupsDir: filepath.Join(dir, "backups"), BackupScheduleFile: filepath.Join(dir, "backups", "schedule.json"),
		FactorioLog: filepath.Join(dir, "game.log"), ConsoleLogFile: filepath.Join(dir, "console.log"),
		// Missing by design. The Go metadata reader must not execute a binary.
		FactorioBinary: filepath.Join(dir, "absent"),
	}
	require.NoError(t, os.MkdirAll(paths.SavesDir, 0700))
	require.NoError(t, os.MkdirAll(paths.ModsDir, 0700))
	writeJSON(t, paths.SettingsFile, map[string]interface{}{
		"token": sentinel, "game_password": sentinel, "max_players": 8, "auto_pause": true,
		"autosave_interval": 5, "autosave_slots": 3, "afk_autokick_interval": 0,
	})
	mods := []map[string]interface{}{{"name": "base", "enabled": true}}
	if id == "2" {
		mods = append(mods, map[string]interface{}{"name": "synthetic-ore", "enabled": true})
	}
	writeJSON(t, filepath.Join(paths.ModsDir, "mod-list.json"), map[string]interface{}{"mods": mods})
	save := filepath.Join(paths.SavesDir, name+".zip")
	require.NoError(t, os.WriteFile(save, []byte("fixture"), 0600))
	timestamp, err := time.Parse(time.RFC3339, saveTime)
	require.NoError(t, err)
	require.NoError(t, os.Chtimes(save, timestamp, timestamp))
	return factorio.ServerRecord{
		ID: id, Name: name, Version: "2.1.28", VersionChannel: "stable", BindIP: "127.0.0.1",
		Port: port, RconPort: port + 10000, RconPass: sentinel, MemoryMiB: 4096,
		LastSave: filepath.Base(save), Paths: paths,
	}
}

// Seed a temporary account rather than letting SetupAuth log a generated password.
func seedOwner(t *testing.T, dsn string) {
	db, err := gorm.Open(sqlite.Open(dsn), &gorm.Config{})
	require.NoError(t, err)
	conn, err := db.DB()
	require.NoError(t, err)
	t.Cleanup(func() { conn.Close() })
	require.NoError(t, db.AutoMigrate(&api.User{}))
	hash, err := bcrypt.GenerateFromPassword([]byte(sentinel), bcrypt.MinCost)
	require.NoError(t, err)
	require.NoError(t, db.Create(&api.User{Username: "owner", Role: "admin", Password: base64.StdEncoding.EncodeToString(hash)}).Error)
}

type baseline struct {
	http    *httptest.Server
	cookie  *http.Cookie
	manager *factorio.ServerManager
}

func setup(t *testing.T) baseline {
	root := t.TempDir()
	t.Setenv("APPDATA", root)
	key := make([]byte, 32)
	_, err := rand.Read(key)
	require.NoError(t, err)
	dsn := fmt.Sprintf("file:baseline-%d?mode=memory&cache=shared", time.Now().UnixNano())
	seedOwner(t, dsn)
	conf := filepath.Join(root, "conf.json")
	writeJSON(t, conf, bootstrap.Config{
		ServersRoot: root, FsmDataDir: root, SQLiteDatabaseFile: dsn, ServerPort: "80",
		CookieEncryptionKey: base64.StdEncoding.EncodeToString(key),
		FactorioRconPort:    44197, FactorioRconPass: sentinel,
	})
	bootstrap.NewConfig([]string{"--conf", conf, "--dir", root, "--servers-root", root, "--fsm-data-dir", root, "--locales-dir", filepath.Join(root, "locales"), "--mod-pack-dir", filepath.Join(root, "instances", "1", "packs")})
	api.SetupAuth()
	api.SetupDB()
	writeJSON(t, filepath.Join(root, "servers.json"), factorio.ServerCatalog{
		Version: 1, NextID: 3, Servers: []factorio.ServerRecord{
			serverRecord(t, root, "2", "Modded", 34198), serverRecord(t, root, "1", "Vanilla", 34197),
		},
	})
	manager, err := factorio.InitServerManager()
	require.NoError(t, err)
	h, err := api.WithPlayRoom(api.NewRouter(), root, net.ParseIP("127.0.0.1"))
	require.NoError(t, err)
	server := httptest.NewServer(h)
	t.Cleanup(server.Close)
	server.Client().Timeout = 5 * time.Second
	server.Client().CheckRedirect = func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }

	login, err := server.Client().Post(server.URL+"/api/login", "application/json",
		strings.NewReader(`{"username":"owner","password":"`+sentinel+`"}`))
	require.NoError(t, err)
	defer login.Body.Close()
	require.Equal(t, http.StatusOK, login.StatusCode)
	require.Len(t, login.Cookies(), 1)
	return baseline{server, login.Cookies()[0], manager}
}
