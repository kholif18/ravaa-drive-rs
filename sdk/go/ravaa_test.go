package ravaa

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func writeJSON(w http.ResponseWriter, status int, body string) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	io.WriteString(w, body)
}

func testServer(t *testing.T) *httptest.Server {
	t.Helper()
	mux := http.NewServeMux()
	mux.HandleFunc("/api/health", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, 200, `{"success":true,"data":{"status":"ok","app":"ravaa-drive","version":"1.0.0"}}`)
	})
	mux.HandleFunc("/api/auth/login", func(w http.ResponseWriter, r *http.Request) {
		var body map[string]any
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			writeJSON(w, 400, `{"success":false,"error":"bad json"}`)
			return
		}
		if body["email"] != "a@b.c" || body["password"] != "rahasia" {
			writeJSON(w, 401, `{"success":false,"error":"Password salah","field":"password"}`)
			return
		}
		http.SetCookie(w, &http.Cookie{Name: "token", Value: "sesi-abc", Path: "/"})
		writeJSON(w, 200, `{"success":true,"user":{"id":"u1","email":"a@b.c","role":"admin"}}`)
	})
	mux.HandleFunc("/api/auth/me", func(w http.ResponseWriter, r *http.Request) {
		cookie, err := r.Cookie("token")
		bearer := r.Header.Get("Authorization")
		if (err != nil || cookie.Value != "sesi-abc") && bearer != "Bearer ravaa_abc" {
			writeJSON(w, 401, `{"success":false,"error":"Unauthorized"}`)
			return
		}
		writeJSON(w, 200, `{"success":true,"data":{"user":{"id":"u1","role":"admin"}}}`)
	})
	mux.HandleFunc("/api/files", func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Query().Get("folderId") != "root folder" {
			writeJSON(w, 400, `{"success":false,"error":"folderId salah"}`)
			return
		}
		writeJSON(w, 200, `{"success":true,"data":{"files":[],"folders":[],"nextCursor":null}}`)
	})
	mux.HandleFunc("/api/folders", func(w http.ResponseWriter, r *http.Request) {
		raw, _ := io.ReadAll(r.Body)
		if strings.Contains(string(raw), "parentId") {
			writeJSON(w, 400, `{"success":false,"error":"parentId tidak boleh ada"}`)
			return
		}
		writeJSON(w, 200, `{"success":true,"data":{"folder":{"id":"f1"}}}`)
	})
	mux.HandleFunc("/api/search", func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Query().Get("q") != "laporan akhir" {
			writeJSON(w, 400, `{"success":false,"error":"q salah"}`)
			return
		}
		writeJSON(w, 200, `{"success":true,"data":{"files":[],"folders":[]}}`)
	})
	mux.HandleFunc("/api/admin/users", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, 409, `{"success":false,"error":"Email sudah digunakan"}`)
	})
	mux.HandleFunc("/api/weird", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, 200, `{"success":false,"error":"aneh"}`)
	})
	srv := httptest.NewServer(mux)
	t.Cleanup(srv.Close)
	return srv
}

func TestHealth(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL+"/", "")
	env, err := c.Health(context.Background())
	if err != nil {
		t.Fatalf("Health: %v", err)
	}
	data := env["data"].(map[string]any)
	if data["status"] != "ok" || data["app"] != "ravaa-drive" {
		t.Fatalf("data tak terduga: %v", data)
	}
}

func TestLoginCookieFlow(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "")
	if _, err := c.Login(context.Background(), "a@b.c", "rahasia"); err != nil {
		t.Fatalf("Login: %v", err)
	}
	// Tanpa login ulang: cookie jar harus membawa sesi ke Me.
	env, err := c.Me(context.Background())
	if err != nil {
		t.Fatalf("Me setelah Login (cookie): %v", err)
	}
	if env["success"] != true {
		t.Fatalf("envelope: %v", env)
	}
}

func TestLoginWrongPasswordField(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "")
	_, err := c.Login(context.Background(), "a@b.c", "salah")
	var apiErr *Error
	if !errors.As(err, &apiErr) {
		t.Fatalf("harap *Error, dapat %T (%v)", err, err)
	}
	if apiErr.Status != 401 || apiErr.Field != "password" {
		t.Fatalf("Error tak terduga: %+v", apiErr)
	}
}

func TestBearerToken(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "ravaa_abc")
	if _, err := c.Me(context.Background()); err != nil {
		t.Fatalf("Me dengan Bearer: %v", err)
	}
}

func TestNoAuth401(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "")
	_, err := c.Me(context.Background())
	var apiErr *Error
	if !errors.As(err, &apiErr) || apiErr.Status != 401 {
		t.Fatalf("harap 401: %v", err)
	}
}

func TestListFilesQueryEncoding(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "")
	if _, err := c.ListFiles(context.Background(), "root folder"); err != nil {
		t.Fatalf("ListFiles: %v", err)
	}
}

func TestCreateFolderOmitsParent(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "")
	if _, err := c.CreateFolder(context.Background(), "Baru", ""); err != nil {
		t.Fatalf("CreateFolder: %v", err)
	}
}

func TestSearchQueryEncoding(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "")
	if _, err := c.Search(context.Background(), "laporan akhir"); err != nil {
		t.Fatalf("Search: %v", err)
	}
}

func TestConflictError(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "")
	_, err := c.Do(context.Background(), http.MethodPost, "/api/admin/users", map[string]any{})
	var apiErr *Error
	if !errors.As(err, &apiErr) || apiErr.Status != 409 || apiErr.Message != "Email sudah digunakan" {
		t.Fatalf("harap 409 Email sudah digunakan: %v", err)
	}
}

func TestSuccessFalseOn200(t *testing.T) {
	srv := testServer(t)
	c := NewClient(srv.URL, "")
	if _, err := c.Do(context.Background(), http.MethodGet, "/api/weird", nil); err == nil {
		t.Fatal("harap error untuk success=false pada HTTP 200")
	}
}
