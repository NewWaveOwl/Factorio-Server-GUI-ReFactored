package api

import (
	"encoding/csv"
	"os"
	"reflect"
	"runtime"
	"strconv"
	"strings"
	"testing"

	"github.com/stretchr/testify/require"
)

// Compare the compiled router without invoking any of its write handlers.
func TestRustRouteInventory(t *testing.T) {
	file, err := os.Open("../../docs/rust-route-inventory.csv")
	require.NoError(t, err)
	defer file.Close()
	rows, err := csv.NewReader(file).ReadAll()
	require.NoError(t, err)
	require.Len(t, rows, len(apiRoutes)+1)

	expected := make(map[string][]string)
	for _, row := range rows[1:] {
		require.GreaterOrEqual(t, len(row), 5)
		require.NotContains(t, expected, row[0])
		expected[row[0]] = row[:5]
	}
	for _, route := range apiRoutes {
		name := runtime.FuncForPC(reflect.ValueOf(route.HandlerFunc).Pointer()).Name()
		handler := name[strings.LastIndex(name, ".")+1:]
		actual := []string{route.Name, route.Method, "/api" + route.Pattern, handler, strconv.FormatBool(route.ServerOff)}
		require.Equal(t, expected[route.Name], actual, "inventory mismatch for %s", route.Name)
		delete(expected, route.Name)
	}
	require.Empty(t, expected)
}
