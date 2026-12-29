package main

import (
	"log"
	"net"
	"net/http"
	"os"

	"github.com/OpenFactorioServerManager/factorio-server-manager/api"
	"github.com/OpenFactorioServerManager/factorio-server-manager/bootstrap"
	"github.com/OpenFactorioServerManager/factorio-server-manager/factorio"
)

var Version = "dev"

// Restrict every route, including upgrades, using the TCP peer address.
func dashboardAccess(next http.Handler, allowed net.IP) http.Handler {
	if allowed == nil {
		return next
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		host, _, err := net.SplitHostPort(r.RemoteAddr)
		peer := net.ParseIP(host)
		if err != nil || (!peer.IsLoopback() && !peer.Equal(allowed)) {
			http.Error(w, "Forbidden", http.StatusForbidden)
			return
		}
		next.ServeHTTP(w, r)
	})
}

func main() {
	log.SetFlags(log.Ldate | log.Ltime)
	log.SetPrefix("[FSM] ")
	log.Printf("FSM version %s", Version)
	api.AppVersion = Version
	// get the all configs based on the flags
	config := bootstrap.NewConfig(os.Args[1:])
	listenIP := os.Getenv("FSM_LISTEN_IP")
	if listenIP == "" {
		listenIP = "0.0.0.0"
	}
	if net.ParseIP(listenIP) == nil {
		log.Fatal("FSM_LISTEN_IP must be an IP address")
	}
	var allowed net.IP
	if addr, set := os.LookupEnv("FSM_ADMIN_IP"); set {
		allowed = net.ParseIP(addr)
		if allowed == nil {
			log.Fatal("FSM_ADMIN_IP must be a single IP address")
		}
	}

	fsmLogFile, err := bootstrap.ConfigureFSMLogging()
	if err != nil {
		log.Printf("failed to configure FSM file logging: %v", err)
	} else {
		defer fsmLogFile.Close()
		log.Printf("FSM log file: %s", bootstrap.FSMLogFile())
	}

	// Initialize managed local Factorio servers. A legacy single-server install
	// is migrated into managed server ID "1" the first time this runs.
	manager, err := factorio.InitServerManager()
	if err != nil {
		log.Fatalf("failed to initialize Factorio server manager: %v", err)
	}

	// setup required mod directories after legacy migration has resolved paths
	factorio.ModStartUp()
	factorio.StartSaveBackupScheduler()
	manager.StartAutostartServers()

	// Initialize authentication system
	api.SetupDB()
	api.SetupAuth()

	// Initialize HTTP router -- also initializes websocket
	router := api.NewRouter()

	displayIP := config.ServerIP
	if displayIP == "" || displayIP == "0.0.0.0" {
		displayIP = "0.0.0.0"
	}
	displayPort := config.ServerPort
	if p := os.Getenv("FSM_PUBLIC_PORT"); p != "" {
		displayPort = p
	}
	log.Printf("FSM starting on: %s:%s", displayIP, displayPort)
	printReadyBanner(config.ServerIP, config.ServerPort, config.FsmDataDir, manager.ListServers())
	handler, err := api.WithPlayRoom(dashboardAccess(router, allowed), config.FsmDataDir, allowed)
	if err != nil {
		log.Fatal(err)
	}
	log.Fatal(http.ListenAndServe(net.JoinHostPort(listenIP, config.ServerPort), handler))
}
