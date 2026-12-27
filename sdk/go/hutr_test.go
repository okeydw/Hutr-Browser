package hutr

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestClientCallsAndValidation(t *testing.T) {
	token := strings.Repeat("a", 64)
	if _, err := NewClient("http://10.0.0.1:47777", token, nil); err == nil {
		t.Fatal("expected loopback validation error")
	}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer "+token {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		var body map[string]any
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			t.Fatal(err)
		}
		w.Header().Set("Content-Type", "application/json")
		switch body["method"] {
		case "list_profiles":
			_, _ = w.Write([]byte(`{"profiles":[{"id":"p1","name":"GoProfile"}]}`))
		case "quick_create_profile":
			_, _ = w.Write([]byte(`{"id":"p2"}`))
		case "cdp_call":
			_, _ = w.Write([]byte(`{"result":{"value":"OK"}}`))
		case "bad":
			w.WriteHeader(http.StatusBadRequest)
			_, _ = w.Write([]byte(`{"error":"bad request"}`))
		default:
			_, _ = w.Write([]byte(`{"ok":true}`))
		}
	}))
	defer srv.Close()

	client, err := NewClient(srv.URL, token, nil)
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	profiles, err := client.ListProfiles(ctx)
	if err != nil || len(profiles) != 1 || profiles[0]["name"] != "GoProfile" {
		t.Fatalf("unexpected profiles: %v %v", profiles, err)
	}
	id, err := client.QuickCreateProfile(ctx, QuickProfileSpec{OS: "android", Browser: "chrome"})
	if err != nil || id != "p2" {
		t.Fatalf("unexpected id: %q %v", id, err)
	}
	res, err := client.CdpCall(ctx, id, "", "Runtime.evaluate", map[string]any{"expression": "1+1"})
	if err != nil || res == nil {
		t.Fatalf("unexpected cdp result: %v %v", res, err)
	}
	var apiErr *APIError
	err = client.Call(ctx, "bad", nil, nil)
	if !errors.As(err, &apiErr) || apiErr.Message != "bad request" {
		t.Fatalf("unexpected api error: %v", err)
	}
}
