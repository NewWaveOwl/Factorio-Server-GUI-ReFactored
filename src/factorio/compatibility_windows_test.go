package factorio

import (
	"archive/zip"
	"os"
	"path/filepath"
	"testing"

	"github.com/stretchr/testify/require"
)

// Characterize the old publisher on disposable copies. M3 must reverse the
// empty-level expectation before Rust is allowed to publish a recovery save.
func TestLegacyWindowsPublication(t *testing.T) {
	for _, scenario := range []string{"empty-level", "locked", "interrupted"} {
		t.Run(scenario, func(t *testing.T) {
			original, err := os.ReadFile("../factorio_testfiles/test_1_1.zip")
			require.NoError(t, err)
			world := filepath.Join(t.TempDir(), "world.zip")
			require.NoError(t, os.WriteFile(world, original, 0600))
			tracker := saveTracker{loaded: world, recovery: true}
			_, err = tracker.stage("/server-save", "")
			require.NoError(t, err)
			switch scenario {
			case "empty-level":
				file, err := os.Create(tracker.target)
				require.NoError(t, err)
				archive := zip.NewWriter(file)
				_, err = archive.Create("world/level.dat")
				require.NoError(t, err)
				require.NoError(t, archive.Close())
				require.NoError(t, file.Close())
				require.NoError(t, tracker.publish())
			case "locked":
				require.NoError(t, os.WriteFile(tracker.target, original, 0600))
				handle, err := os.Open(world)
				require.NoError(t, err)
				defer handle.Close()
				require.Error(t, tracker.publish())
				require.FileExists(t, tracker.target)
			case "interrupted":
				require.NoError(t, os.WriteFile(tracker.target, original, 0600))
				require.NoError(t, os.Rename(tracker.target, tracker.target+".interrupted"))
				require.Error(t, tracker.publish())
			}
			current, err := os.ReadFile(world)
			require.NoError(t, err)
			if scenario == "empty-level" {
				require.NotEqual(t, original, current)
			} else {
				require.Equal(t, original, current)
			}
		})
	}
}
