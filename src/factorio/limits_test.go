package factorio

import (
	"path/filepath"
	"runtime"
	"testing"
)

func TestMemoryLimit(t *testing.T) {
	for _, v := range []int{-1, 1, 511, 1048577} {
		if validateLimit(v) == nil {
			t.Fatal(v)
		}
	}
	if validateLimit(0) != nil {
		t.Fatal("disabled limit")
	}
	if runtime.GOOS != "windows" || runtime.GOARCH == "386" {
		return
	}
	m := &ServerManager{catalogFile: filepath.Join(t.TempDir(), "servers.json")}
	m.catalog.Servers = []ServerRecord{{ID: "1"}, {ID: "2"}}
	s := serverFromRecord(m.catalog.Servers[0])
	if err := m.SetMemory(s, 4096); err != nil {
		t.Fatal(err)
	}
	if err := m.loadCatalog(); err != nil {
		t.Fatal(err)
	}
	if serverFromRecord(m.catalog.Servers[0]).MemoryMiB != 4096 || m.catalog.Servers[1].MemoryMiB != 0 {
		t.Fatal("limit not isolated")
	}
	s.Running = true
	if m.SetMemory(s, 0) == nil {
		t.Fatal("changed a running server")
	}
}
