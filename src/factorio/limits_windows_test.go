package factorio

import (
	"context"
	"golang.org/x/sys/windows"
	"io"
	"os"
	"os/exec"
	"testing"
	"time"
	"unsafe"
)

// Ask an actual child process about its innermost job after assignment.
func TestWindowsGameJob(t *testing.T) {
	if os.Getenv("FSM_JOB_TEST_CHILD") == "yes" {
		var b [1]byte
		if _, err := io.ReadFull(os.Stdin, b[:]); err != nil {
			t.Fatal(err)
		}
		var info windows.JOBOBJECT_EXTENDED_LIMIT_INFORMATION
		if err := windows.QueryInformationJobObject(0, windows.JobObjectExtendedLimitInformation, uintptr(unsafe.Pointer(&info)), uint32(unsafe.Sizeof(info)), nil); err != nil {
			t.Fatal(err)
		}
		if info.BasicLimitInformation.LimitFlags&windows.JOB_OBJECT_LIMIT_PROCESS_MEMORY == 0 || info.ProcessMemoryLimit != 1024<<20 {
			t.Fatal("unexpected process limit", info.ProcessMemoryLimit)
		}
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, os.Args[0], "-test.run=^TestWindowsGameJob$")
	cmd.Env = append(os.Environ(), "FSM_JOB_TEST_CHILD=yes")
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	stdin, err := cmd.StdinPipe()
	if err != nil {
		t.Fatal(err)
	}
	if err = startLimited(cmd, 1024); err != nil {
		t.Fatal(err)
	}
	_, err = stdin.Write([]byte{1})
	stdin.Close()
	if err != nil {
		t.Error(err)
	}
	if err = cmd.Wait(); err != nil {
		t.Fatal(err)
	}
}
