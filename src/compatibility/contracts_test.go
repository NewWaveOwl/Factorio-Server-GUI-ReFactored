package compatibility

import (
	"encoding/json"
	"io"
	"net/http"
	"os"
	"runtime"
	"strconv"
	"strings"
	"testing"
	"time"

	hub "github.com/OpenFactorioServerManager/factorio-server-manager/api/websocket"
	"github.com/gorilla/websocket"
	"github.com/stretchr/testify/require"
)

func contract(t *testing.T, name string) string {
	t.Helper()
	raw, err := os.ReadFile("../../rust/tests/contracts/" + name + ".json")
	require.NoError(t, err)
	return string(raw)
}

func (b baseline) get(t *testing.T, path string, auth bool, status int) []byte {
	t.Helper()
	req, err := http.NewRequest(http.MethodGet, b.http.URL+path, nil)
	require.NoError(t, err)
	if auth {
		req.AddCookie(b.cookie)
	}
	resp, err := b.http.Client().Do(req)
	require.NoError(t, err)
	defer resp.Body.Close()
	require.Equal(t, status, resp.StatusCode, path)
	body, err := io.ReadAll(resp.Body)
	require.NoError(t, err)
	require.NotContains(t, string(body), sentinel)
	return body
}

func (b baseline) subscribe(t *testing.T) *websocket.Conn {
	t.Helper()
	const room = "servers:2:status"
	for _, name := range []string{"server_status", "servers", "servers:1:status", room} {
		hub.WebsocketHub.GetRoom(name)
	}
	dialer := websocket.Dialer{HandshakeTimeout: 5 * time.Second}
	header := http.Header{"Cookie": {b.cookie.Name + "=" + b.cookie.Value}}
	conn, _, err := dialer.Dial("ws"+strings.TrimPrefix(b.http.URL, "http")+"/ws", header)
	require.NoError(t, err)
	t.Cleanup(func() { conn.Close() })
	require.NoError(t, conn.SetWriteDeadline(time.Now().Add(5*time.Second)))
	require.NoError(t, conn.SetReadDeadline(time.Now().Add(5*time.Second)))
	require.NoError(t, conn.WriteJSON(map[string]hub.WsControls{"controls": {Type: "subscribe", Value: room}}))
	// Wait for a room echo so registration completes before emitting status.
	require.NoError(t, conn.WriteJSON(map[string]string{"room_name": room, "message": "ready"}))
	var echo struct{ Message string }
	require.NoError(t, conn.ReadJSON(&echo))
	require.Equal(t, "ready", echo.Message)
	return conn
}

func TestGoBaseline(t *testing.T) {
	b := setup(t)
	require.JSONEq(t, `{"admin":false,"owner":false,"can_play":false}`, string(b.get(t, "/api/play/session", false, 200)))
	b.get(t, "/api/play/servers", false, 403)
	b.get(t, "/api/servers", false, 401)
	b.get(t, "/ws", false, 303)
	missing := b.get(t, "/api/servers/unknown/status", true, 404)
	require.JSONEq(t, `"server not found"`, string(missing))
	defaultStatus := b.get(t, "/api/server/status", true, 200)
	require.JSONEq(t, string(defaultStatus), string(b.get(t, "/api/servers/1/status", true, 200)))
	var first struct{ ID string }
	require.NoError(t, json.Unmarshal(defaultStatus, &first))
	require.Equal(t, "1", first.ID)

	t.Run("play-list", b.checkList)
	t.Run("get-effects", b.auditReads)
	t.Run("status-room", b.checkStatus)
}

func (b baseline) checkList(t *testing.T) {
	body := b.get(t, "/api/play/servers", true, 200)
	var list map[string]json.RawMessage
	require.NoError(t, json.Unmarshal(body, &list))
	require.Len(t, list, 2)
	supported := runtime.GOOS == "windows" && runtime.GOARCH != "386"
	require.Equal(t, strconv.FormatBool(supported), string(list["memory_supported"]))
	// Go serializes filesystem timestamps in the host time zone.
	stamp, err := time.Parse(time.RFC3339, saveTime)
	require.NoError(t, err)
	expected := strings.ReplaceAll(contract(t, "play-servers"), saveTime, stamp.Local().Format(time.RFC3339))
	require.JSONEq(t, expected, string(list["servers"]))

	measure(t, "GET /api/play/servers", func(_ int) {
		require.JSONEq(t, string(body), string(b.get(t, "/api/play/servers", true, 200)))
	})
}

func (b baseline) checkStatus(t *testing.T) {
	conn := b.subscribe(t)
	one, ok := b.manager.GetServer("1")
	require.True(t, ok)
	two, ok := b.manager.GetServer("2")
	require.True(t, ok)
	one.SetRunning(true)
	two.SetRunning(true)
	var event map[string]interface{}
	require.NoError(t, conn.ReadJSON(&event))
	message, ok := event["message"].(string)
	require.True(t, ok, "Go sends status as a JSON string")
	require.NotContains(t, message, sentinel)
	require.JSONEq(t, string(b.get(t, "/api/servers/2/status", true, 200)), message)
	var status map[string]interface{}
	require.NoError(t, json.Unmarshal([]byte(message), &status))
	require.Contains(t, status, "paths")
	delete(status, "paths")
	payload, err := json.Marshal(status)
	require.NoError(t, err)
	event["message"] = string(payload)
	normalized, err := json.Marshal(event)
	require.NoError(t, err)
	require.JSONEq(t, contract(t, "status-event"), string(normalized))
	measureStatus(t, conn, two)
}
