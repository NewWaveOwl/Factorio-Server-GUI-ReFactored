package factorio

import (
	"errors"
	"log"
	"strconv"
	"strings"

	"github.com/OpenFactorioServerManager/rcon"
)

// The manager's save button and the WebSocket console share the same save guard.
func (server *Server) ConsoleCommand(command string) (int, error) {
	if !server.GetRunning() || server.Rcon == nil {
		return 0, errors.New("server is not running or RCON is unavailable")
	}
	if fields := strings.Fields(command); len(fields) > 0 {
		switch strings.ToLower(fields[0]) {
		case "/save", "/server-save":
			return server.manualSave(command)
		}
	}
	return server.Rcon.Write(command)
}

func (server *Server) connectRC() error {
	var err error
	host := "127.0.0.1"
	// Always connect to localhost - ServerIP is for display only
	rconAddr := host + ":" + strconv.Itoa(server.rconPort())
	server.Rcon, err = rcon.Dial(rconAddr, server.rconPass())
	if err != nil {
		log.Printf("Cannot create rcon session: %s", err)
		return err
	}
	log.Printf("rcon session established on %s", rconAddr)
	if server.saves != nil {
		go server.saves.readReplies(server.Rcon)
	}

	return nil
}
