package factorio

import (
	"context"
	"os"
	"path/filepath"
	"testing"
)

func TestWorldValidation(t *testing.T) {
	w := WorldOptions{StartingArea: 1, Controls: map[string]ResourceControl{"iron-ore": {1, 1, 1}}}
	if err := w.Validate(); err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	s := Server{Paths: InstancePaths{SavesDir: dir}}
	existing := filepath.Join(dir, "old.zip")
	if err := os.WriteFile(existing, []byte("existing"), 0600); err != nil {
		t.Fatal(err)
	}
	for _, name := range []string{"old", "old.zip", "../other", "bad:name"} {
		if _, err := s.GenerateWorld(context.Background(), name, w, false); err == nil {
			t.Fatal(name)
		}
	}
	if raw, _ := os.ReadFile(existing); string(raw) != "existing" {
		t.Fatal("save was overwritten")
	}
	w.Width = -1
	if w.Validate() == nil {
		t.Fatal("negative width")
	}
	w.Width = 0
	w.Controls["unknown"] = ResourceControl{}
	if w.Validate() == nil {
		t.Fatal("unexpected resource")
	}
}
