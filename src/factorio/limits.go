package factorio

import (
	"errors"
	"runtime"
	"sync"
)

// The registry avoids copying mutexes when the legacy default server is copied.
var operations sync.Map

func (s *Server) reserve() bool { _, busy := operations.LoadOrStore(s, struct{}{}); return !busy }
func (s *Server) release()      { operations.Delete(s) }

func validateLimit(mib int) error {
	if mib == 0 {
		return nil
	}
	if runtime.GOOS != "windows" || runtime.GOARCH == "386" {
		return errors.New("per-process memory limits require 64-bit Windows")
	}
	if mib < 512 || mib > 1048576 {
		return errors.New("use 512–1048576 MiB or 0 to inherit the host limit")
	}
	return nil
}

func (m *ServerManager) SetMemory(s *Server, mib int) error {
	if err := validateLimit(mib); err != nil {
		return err
	}
	if !s.reserve() {
		return errors.New("server is busy")
	}
	defer s.release()
	if s.GetRunning() {
		return errors.New("stop the server before changing memory")
	}
	old := s.MemoryMiB
	s.MemoryMiB = mib
	if err := m.UpdateServer(s); err != nil {
		s.MemoryMiB = old
		return err
	}
	return nil
}
