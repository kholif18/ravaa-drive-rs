// Package ravaa adalah klien HTTP API Ravaa-Drive — hanya stdlib Go.
//
// Kontrak yang sama dengan SDK TypeScript (frontend/src/lib/api.ts)
// dan Python (sdk/python/): semua respons berbentuk envelope JSON
// {"success": bool, "data": ... | "error": string, "field"?: string}
// dan kegagalan selalu dikembalikan sebagai *Error.
//
// Autentikasi ada dua jalur:
//
//   - Cookie sesi (default): Login menyimpan cookie `token` pada
//     cookie jar milik Client, panggilan berikutnya otomatis membawa
//     sesi — sama seperti browser.
//   - Bearer: isi Token (JWT sesi atau token mobile ravaa_… dari
//     MobileLogin); dikirim sebagai header Authorization.
package ravaa

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/cookiejar"
	"net/url"
	"strings"
)

// Client adalah klien API Ravaa-Drive. Buat dengan NewClient.
type Client struct {
	// BaseURL adalah URL dasar server, mis. "http://127.0.0.1:2713"
	// (tanpa slash akhir; slash akhir akan dipangkas).
	BaseURL string
	// Token, bila diisi, dikirim sebagai Authorization: Bearer.
	Token string
	// HTTP adalah http.Client yang dipakai (default: client dengan
	// cookie jar). Boleh diganti untuk test/kustomisasi transport.
	HTTP *http.Client
}

// NewClient membuat Client dengan cookie jar internal sehingga sesi
// hasil Login bertahan antar-panggilan.
func NewClient(baseURL, token string) *Client {
	jar, _ := cookiejar.New(nil)
	return &Client{
		BaseURL: strings.TrimRight(baseURL, "/"),
		Token:   token,
		HTTP:    &http.Client{Jar: jar},
	}
}

func (c *Client) httpClient() *http.Client {
	if c.HTTP != nil {
		return c.HTTP
	}
	return http.DefaultClient
}

// Error adalah kegagalan API (envelope success=false) atau HTTP mesti.
type Error struct {
	// Status adalah kode HTTP (0 bila request gagal sebelum respons).
	Status int
	// Message adalah teks `error` dari server.
	Message string
	// Field adalah nama field terkait bila server mengirimnya.
	Field string
}

func (e *Error) Error() string {
	if e.Field != "" {
		return fmt.Sprintf("ravaa: HTTP %d: %s (field: %s)", e.Status, e.Message, e.Field)
	}
	return fmt.Sprintf("ravaa: HTTP %d: %s", e.Status, e.Message)
}

// Do menjalankan request generik — pintu masuk untuk semua path
// OpenAPI. Mengembalikan envelope sukses apa adanya (biasanya
// {"success": true, "data": {...}}; khusus login berbentuk
// {"success": true, "user": {...}} — quirk API lama). Body non-nil
// dienkode sebagai JSON.
func (c *Client) Do(ctx context.Context, method, path string, body any) (map[string]any, error) {
	var reader io.Reader
	if body != nil {
		raw, err := json.Marshal(body)
		if err != nil {
			return nil, fmt.Errorf("ravaa: encode body: %w", err)
		}
		reader = bytes.NewReader(raw)
	}
	req, err := http.NewRequestWithContext(ctx, method, c.BaseURL+path, reader)
	if err != nil {
		return nil, fmt.Errorf("ravaa: buat request: %w", err)
	}
	req.Header.Set("Accept", "application/json")
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if c.Token != "" {
		req.Header.Set("Authorization", "Bearer "+c.Token)
	}

	resp, err := c.httpClient().Do(req)
	if err != nil {
		return nil, &Error{Status: 0, Message: err.Error()}
	}
	defer resp.Body.Close()
	raw, _ := io.ReadAll(resp.Body)

	env := map[string]any{}
	if len(bytes.TrimSpace(raw)) > 0 {
		if err := json.Unmarshal(raw, &env); err != nil {
			return nil, &Error{Status: resp.StatusCode, Message: "respons bukan JSON"}
		}
	}
	if resp.StatusCode >= 400 || env["success"] != true {
		return nil, errorFromEnv(resp.StatusCode, env)
	}
	return env, nil
}

func errorFromEnv(status int, env map[string]any) *Error {
	e := &Error{Status: status, Message: "Request gagal"}
	if msg, ok := env["error"].(string); ok && msg != "" {
		e.Message = msg
	}
	if f, ok := env["field"].(string); ok {
		e.Field = f
	}
	return e
}

func strOrNil(s string) any {
	if s == "" {
		return nil
	}
	return s
}

// Health memanggil GET /api/health (liveness publik).
func (c *Client) Health(ctx context.Context) (map[string]any, error) {
	return c.Do(ctx, http.MethodGet, "/api/health", nil)
}

// Login memanggil POST /api/auth/login. Sesi disimpan sebagai cookie
// pada jar client; respons berbentuk {"success": true, "user": {...}}.
func (c *Client) Login(ctx context.Context, email, password string) (map[string]any, error) {
	return c.Do(ctx, http.MethodPost, "/api/auth/login", map[string]any{
		"email": email, "password": password,
	})
}

// MobileLogin memanggil POST /api/auth/mobile-login; respons berisi
// token ravaa_… yang bisa dipakai sebagai Bearer pada client lain.
func (c *Client) MobileLogin(ctx context.Context, email, password, deviceName string) (map[string]any, error) {
	body := map[string]any{"email": email, "password": password}
	if deviceName != "" {
		body["deviceName"] = deviceName
	}
	return c.Do(ctx, http.MethodPost, "/api/auth/mobile-login", body)
}

// Me memanggil GET /api/auth/me (user sesi aktif).
func (c *Client) Me(ctx context.Context) (map[string]any, error) {
	return c.Do(ctx, http.MethodGet, "/api/auth/me", nil)
}

// Logout memanggil POST /api/auth/logout (hapus cookie sesi).
func (c *Client) Logout(ctx context.Context) (map[string]any, error) {
	return c.Do(ctx, http.MethodPost, "/api/auth/logout", map[string]any{})
}

// ListFiles memanggil GET /api/files?folderId= (folderID kosong = tanpa query).
func (c *Client) ListFiles(ctx context.Context, folderID string) (map[string]any, error) {
	path := "/api/files"
	if folderID != "" {
		path += "?" + url.Values{"folderId": {folderID}}.Encode()
	}
	return c.Do(ctx, http.MethodGet, path, nil)
}

// CreateFolder memanggil POST /api/folders {name, parentId?}.
func (c *Client) CreateFolder(ctx context.Context, name, parentID string) (map[string]any, error) {
	body := map[string]any{"name": name}
	if parentID != "" {
		body["parentId"] = parentID
	}
	return c.Do(ctx, http.MethodPost, "/api/folders", body)
}

// DeleteFile memanggil DELETE /api/files/{fileId} (pindah ke trash).
func (c *Client) DeleteFile(ctx context.Context, fileID string) (map[string]any, error) {
	return c.Do(ctx, http.MethodDelete, "/api/files/"+url.PathEscape(fileID), nil)
}

// Search memanggil GET /api/search?q= (query < 2 char diabaikan server).
func (c *Client) Search(ctx context.Context, q string) (map[string]any, error) {
	return c.Do(ctx, http.MethodGet, "/api/search?"+url.Values{"q": {q}}.Encode(), nil)
}

// ListNotes memanggil GET /api/notes.
func (c *Client) ListNotes(ctx context.Context) (map[string]any, error) {
	return c.Do(ctx, http.MethodGet, "/api/notes", nil)
}

// CreateNote memanggil POST /api/notes — body mengikuti UI web
// (tags adalah string; string kosong dikirim apa adanya).
func (c *Client) CreateNote(ctx context.Context, title, content, notebookID, tags string) (map[string]any, error) {
	return c.Do(ctx, http.MethodPost, "/api/notes", map[string]any{
		"title": title, "content": content,
		"notebookId": strOrNil(notebookID), "tags": tags,
	})
}

// ListTodoLists memanggil GET /api/todo-lists.
func (c *Client) ListTodoLists(ctx context.Context) (map[string]any, error) {
	return c.Do(ctx, http.MethodGet, "/api/todo-lists", nil)
}

// CreateTodoList memanggil POST /api/todo-lists {name}.
func (c *Client) CreateTodoList(ctx context.Context, name string) (map[string]any, error) {
	return c.Do(ctx, http.MethodPost, "/api/todo-lists", map[string]any{"name": name})
}

// ListTodos memanggil GET /api/todos?listId=.
func (c *Client) ListTodos(ctx context.Context, listID string) (map[string]any, error) {
	path := "/api/todos"
	if listID != "" {
		path += "?" + url.Values{"listId": {listID}}.Encode()
	}
	return c.Do(ctx, http.MethodGet, path, nil)
}

// CreateTodo memanggil POST /api/todos — dueDate/listID kosong dikirim null.
func (c *Client) CreateTodo(ctx context.Context, title, priority, dueDate, listID string) (map[string]any, error) {
	return c.Do(ctx, http.MethodPost, "/api/todos", map[string]any{
		"title": title, "priority": priority,
		"dueDate": strOrNil(dueDate), "listId": strOrNil(listID),
	})
}

// ListContacts memanggil GET /api/contacts.
func (c *Client) ListContacts(ctx context.Context) (map[string]any, error) {
	return c.Do(ctx, http.MethodGet, "/api/contacts", nil)
}

// CreateContact memanggil POST /api/contacts — payload diteruskan apa adanya.
func (c *Client) CreateContact(ctx context.Context, payload map[string]any) (map[string]any, error) {
	return c.Do(ctx, http.MethodPost, "/api/contacts", payload)
}

// VaultKeyPackage memanggil GET /api/vault/key-package.
func (c *Client) VaultKeyPackage(ctx context.Context) (map[string]any, error) {
	return c.Do(ctx, http.MethodGet, "/api/vault/key-package", nil)
}

// ListVaultFiles memanggil GET /api/vault/files (metadata terenkripsi).
func (c *Client) ListVaultFiles(ctx context.Context) (map[string]any, error) {
	return c.Do(ctx, http.MethodGet, "/api/vault/files", nil)
}
