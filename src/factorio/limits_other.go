//go:build !windows

package factorio

import "os/exec"

func startLimited(cmd *exec.Cmd, mib int) error {
	if err := validateLimit(mib); err != nil {
		return err
	}
	return cmd.Start()
}
