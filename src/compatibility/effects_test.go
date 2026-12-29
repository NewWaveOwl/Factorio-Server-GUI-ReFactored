package compatibility

import (
	"crypto/sha256"
	"encoding/csv"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/OpenFactorioServerManager/factorio-server-manager/api"
	"github.com/OpenFactorioServerManager/factorio-server-manager/bootstrap"
	"github.com/stretchr/testify/require"
)

// The portal and version handlers must never reach a remote service.
type offline struct{}

func (offline) RoundTrip(*http.Request) (*http.Response, error) {
	return nil, errors.New("offline fixture")
}

func state(t *testing.T, root string) map[string]string {
	t.Helper()
	snapshot := map[string]string{}
	err := filepath.Walk(root, func(path string, info os.FileInfo, err error) error {
		if err != nil {
			return err
		}
		if info.IsDir() {
			snapshot[path] = "dir"
			return nil
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		snapshot[path] = fmt.Sprintf("%x:%d", sha256.Sum256(data), info.ModTime().UnixNano())
		return nil
	})
	require.NoError(t, err)
	var changes int
	require.NoError(t, api.GetDB().Raw("SELECT total_changes()").Scan(&changes).Error)
	snapshot["sqlite"] = fmt.Sprint(changes)
	return snapshot
}

func (b baseline) auditReads(t *testing.T) {
	inventory, err := os.Open("../../docs/rust-route-inventory.csv")
	require.NoError(t, err)
	defer inventory.Close()
	rows, err := csv.NewReader(inventory).ReadAll()
	require.NoError(t, err)
	root := bootstrap.GetConfig().ServersRoot
	// Credentials and manager logs in the Go app can be cwd-relative.
	cwd, err := os.Getwd()
	require.NoError(t, err)
	require.NoError(t, os.Chdir(root))
	t.Cleanup(func() { require.NoError(t, os.Chdir(cwd)) })
	old := http.DefaultTransport
	http.DefaultTransport = offline{}
	defer func() { http.DefaultTransport = old }()
	server, ok := b.manager.GetServer("1")
	require.True(t, ok)
	p := server.Paths
	// Explicit commands have a separate disposition. Never run them in a read sweep.
	commands := map[string]bool{"ScopedRemoveSave": true, "RemoveSave": true, "ScopedCreateSave": true, "CreateSave": true, "StopServer": true, "KillServer": true, "LogoutUser": true, "ModPortalLogout": true}
	replacements := strings.NewReplacer("{serverID}", "1", "{save}", "Vanilla.zip", "{name}", "backup.zip", "{preset}", "1", "{lang}", "en", "{mod}", "example", "{modpack}", "example")
	lazy := map[string]bool{"ScopedGetManifest": true, "ScopedPreviewManifest": true, "ScopedListInstalledMods": true, "ListInstalledMods": true, "ModPacksList": true, "ModPackDownload": true, "ModPackListMods": true, "ListPresets": true}
	count := 0
	for _, row := range rows[1:] {
		if row[1] != "GET" || commands[row[0]] {
			continue
		}
		count++
		t.Run(row[0], func(t *testing.T) {
			// Reset lazy initialization for every alias, then repeat the identical read.
			presets := filepath.Join(p.Root, "presets")
			require.NoError(t, os.RemoveAll(presets))
			require.NoError(t, os.RemoveAll(p.ModPackDir))
			require.NoError(t, os.RemoveAll(p.ConfigFile))
			require.NoError(t, os.RemoveAll(filepath.Join(p.ModsDir, "mod-list.json")))
			require.NoError(t, api.GetDB().Exec("DELETE FROM server_mod_manifests").Error)
			for _, populated := range []bool{false, true} {
				if populated {
					require.NoError(t, os.MkdirAll(presets, 0700))
					writeJSON(t, filepath.Join(presets, "1.json"), map[string]string{"name": "1"})
					require.NoError(t, os.MkdirAll(filepath.Join(p.ModPackDir, "example"), 0700))
					writeJSON(t, filepath.Join(p.ModPackDir, "example", "mod-list.json"), map[string]interface{}{"mods": []string{}})
					writeJSON(t, filepath.Join(p.ModsDir, "mod-list.json"), map[string]interface{}{"mods": []string{}})
					require.NoError(t, os.WriteFile(p.ConfigFile, []byte("[general]\nlocale=en\n"), 0600))
				}
				req := httptest.NewRequest("GET", replacements.Replace(row[2]), nil)
				req.RemoteAddr = "127.0.0.1:5000"
				req.AddCookie(b.cookie)
				w := httptest.NewRecorder()
				before := state(t, root)
				b.http.Config.Handler.ServeHTTP(w, req)
				after := state(t, root)
				require.NotEqual(t, 401, w.Code)
				require.NotEqual(t, 403, w.Code)
				rewrite := row[0] == "LoadConfig" || row[0] == "ScopedLoadConfig"
				require.Equal(t, rewrite || (!populated && lazy[row[0]]), !reflect.DeepEqual(before, after), "populated=%v code=%d", populated, w.Code)
			}
		})
	}
	require.Equal(t, 50, count)
}
