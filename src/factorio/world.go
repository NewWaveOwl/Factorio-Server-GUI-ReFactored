package factorio

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/OpenFactorioServerManager/factorio-server-manager/bootstrap"
)

type ResourceControl struct {
	Frequency float64 `json:"frequency"`
	Size      float64 `json:"size"`
	Richness  float64 `json:"richness,omitempty"`
}
type WorldOptions struct {
	Seed         *uint32                    `json:"seed"`
	Width        int                        `json:"width"`
	Height       int                        `json:"height"`
	StartingArea float64                    `json:"starting_area"`
	Peaceful     bool                       `json:"peaceful_mode"`
	Controls     map[string]ResourceControl `json:"autoplace_controls"`
}

func (opts WorldOptions) Validate() error {
	for _, d := range []int{opts.Width, opts.Height} {
		if d != 0 && (d < 64 || d > 2000000) {
			return errors.New("use 0 for infinite or 64–2000000 tiles")
		}
	}
	if opts.StartingArea < 0.17 || opts.StartingArea > 6 {
		return errors.New("starting area must be 17–600%")
	}
	for name, c := range opts.Controls {
		switch name {
		case "iron-ore", "copper-ore", "coal", "stone", "uranium-ore", "crude-oil", "water", "trees", "enemy-base":
		default:
			return errors.New("unknown resource")
		}
		if c.Frequency < 0 || c.Frequency > 6 || c.Size < 0 || c.Size > 6 || c.Richness < 0 || c.Richness > 6 {
			return errors.New("invalid resource multiplier")
		}
	}
	return nil
}

// Generate into an isolated directory on the same volume. Publish only a
// completed zip, and never replace an existing save (even on concurrent import).
func (s *Server) GenerateWorld(ctx context.Context, name string, opts WorldOptions, preview bool) ([]byte, error) {
	if err := opts.Validate(); err != nil {
		return nil, err
	}
	if !s.reserve() {
		return nil, errors.New("server is busy")
	}
	defer s.release()
	if s.GetRunning() {
		return nil, errors.New("stop the game before generating a map")
	}
	dir := s.savesDir()
	path, base, err := SavePathForCreateInDir(dir, name)
	if err != nil || len(base) > 100 || strings.ContainsAny(base, ":*?\"<>|\x00\r\n") {
		return nil, errors.New("choose a valid map name")
	}
	if !preview {
		if _, err := os.Stat(path); !os.IsNotExist(err) {
			return nil, errors.New("choose an unused map name")
		}
	}
	if m := GetServerManager(); m != nil {
		if err := m.EnsureServerVersion(s); err != nil {
			return nil, errors.New("could not prepare the installed game version")
		}
	}
	temp, err := os.MkdirTemp(dir, ".world-")
	if err != nil {
		return nil, errors.New("could not create map workspace")
	}
	defer os.RemoveAll(temp)
	data, _ := json.Marshal(opts)
	settings := filepath.Join(temp, "map-gen-settings.json")
	if err := os.WriteFile(settings, data, 0600); err != nil {
		return nil, errors.New("could not write map settings")
	}
	out := filepath.Join(temp, base)
	args := []string{"--config", s.configFile(), "--mod-directory", s.modsDir(), "--map-gen-settings", settings}
	if preview {
		out = filepath.Join(temp, "preview.png")
		args = append(args, "--generate-map-preview", out, "--map-preview-size", "512")
	} else {
		args = append(args, "--create", out)
	}
	ctx, cancel := context.WithTimeout(ctx, 5*time.Minute)
	defer cancel()
	cmd := factorioCommand(ctx, bootstrap.GetConfig(), s.factorioBinary(), args...)
	if err := startLimited(cmd, s.MemoryMiB); err != nil {
		return nil, errors.New("could not launch map generator")
	}
	if err := cmd.Wait(); err != nil {
		return nil, errors.New("map generation failed, check installed mods and the game log")
	}
	if preview {
		img, err := os.ReadFile(out)
		if err != nil {
			return nil, errors.New("preview unavailable")
		}
		return img, nil
	}
	if err := os.Link(out, path); err != nil {
		return nil, errors.New("could not publish map, check name and filesystem hard-link support")
	}
	return nil, nil
}
