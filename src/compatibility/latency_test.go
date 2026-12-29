package compatibility

import (
	"encoding/json"
	"io"
	"log"
	"sort"
	"testing"
	"time"

	"github.com/OpenFactorioServerManager/factorio-server-manager/factorio"
	"github.com/gorilla/websocket"
	"github.com/stretchr/testify/require"
)

// Warm loopback samples include client-side contract checks. Timings are
// diagnostic only. A slow runner must never change a compatibility verdict.
func measure(t *testing.T, label string, sample func(int)) {
	t.Helper()
	samples := make([]time.Duration, 100)
	batch := time.Now()
	for i := range samples {
		start := time.Now()
		sample(i)
		samples[i] = time.Since(start)
	}
	mean := time.Since(batch) / time.Duration(len(samples))
	sort.Slice(samples, func(i, j int) bool { return samples[i] < samples[j] })
	t.Logf("%s n=%d p50=%s p95=%s batch mean=%s", label, len(samples), elapsed(samples[49]), elapsed(samples[94]), mean)
}

func elapsed(d time.Duration) string {
	if d == 0 {
		return "below clock resolution"
	}
	return d.String()
}

func measureStatus(t *testing.T, conn *websocket.Conn, server *factorio.Server) {
	// Suppress the legacy logger's line per state transition.
	defer log.SetOutput(log.Writer())
	log.SetOutput(io.Discard)
	measure(t, "SetRunning to status event", func(i int) {
		require.NoError(t, conn.SetReadDeadline(time.Now().Add(5*time.Second)))
		running := i%2 == 1
		server.SetRunning(running)
		var event struct {
			Room    string `json:"room_name"`
			Message string
		}
		require.NoError(t, conn.ReadJSON(&event))
		require.Equal(t, "servers:"+server.ID+":status", event.Room)
		var status struct {
			ID      string
			Running *bool
		}
		require.NoError(t, json.Unmarshal([]byte(event.Message), &status))
		require.Equal(t, server.ID, status.ID)
		require.NotNil(t, status.Running)
		require.Equal(t, running, *status.Running)
	})
}
