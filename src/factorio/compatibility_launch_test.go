package factorio

import (
	"context"
	"github.com/OpenFactorioServerManager/factorio-server-manager/bootstrap"
	"github.com/stretchr/testify/require"
	"os"
	"path/filepath"
	"testing"
)

func TestLegacyLaunchContract(t *testing.T) {
	dir := t.TempDir()
	path := func(name string) string { return filepath.Join(dir, name) }
	require.NoError(t, os.WriteFile(path("world one.zip"), []byte("fixture"), 0600))
	// The missing executable lets us inspect the real launch arguments without starting a child.
	for _, save := range []string{"Load Latest", "world one.zip"} {
		server := Server{BindIP: "127.0.0.1", Port: 34199, RconPort: 44199, RconPass: "dummy", Savefile: save,
			Version: Version{2, 1, 28, 0}, Paths: InstancePaths{FactorioBinary: path("absent"), SavesDir: dir, ConfigFile: path("config.ini"), ModsDir: path("mods"), SettingsFile: path("settings.json"), AdminFile: path("admins.json"), ConsoleLogFile: path("console.log")}}
		require.Error(t, server.startProcess())
		require.NotNil(t, server.Cmd)
		expected := []string{path("absent"), "--config", path("config.ini"), "--mod-directory", path("mods"), "--bind", "127.0.0.1", "--port", "34199", "--server-settings", path("settings.json"), "--rcon-bind", "127.0.0.1:44199", "--rcon-password", "[REDACTED]", "--server-adminlist", path("admins.json")}
		if save == "Load Latest" {
			expected = append(expected, "--start-server-load-latest")
		} else {
			expected = append(expected, "--start-server", path(save))
		}
		require.Equal(t, append(expected, "--console-log", path("console.log")), redactedServerArgs(server.Cmd.Args))
	}
	cfg := bootstrap.Config{GlibcCustom: "true", GlibcLocation: path("ld"), GlibcLibLoc: path("libs")}
	cmd := factorioCommand(context.Background(), cfg, path("game"), "--version")
	require.Equal(t, []string{path("ld"), "--library-path", path("libs"), path("game"), "--executable-path", path("game"), "--version"}, cmd.Args)
}
