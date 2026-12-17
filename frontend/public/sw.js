/* Ravaa Drive service worker
 *
 * Strategy:
 * - API routes (/api/...) are NEVER cached — they carry private data
 *   (file bytes, listings, auth). Offline mode shows the shell instead.
 * - RSC/Flight payloads (Next.js App Router client navigations, `?_rsc=`)
 *   are NEVER cached — stale payloads reference module chunks that may no
 *   longer exist after a rebuild, which crashes the React Flight client
 *   ("Cannot read properties of null (reading 'enqueueModel')").
 * - Navigations: network-first, falling back to the last cached shell
 *   (/login page) so the app still opens offline.
 * - Static assets (JS/CSS chunks, icons): stale-while-revalidate.
 *
 * Dev mode (?env=dev): the SW immediately takes over, purges ALL caches,
 * and unregisters itself. Turbopack recompiles modules constantly, so any
 * caching in dev serves stale code/payloads and breaks the app.
 *
 * Bump CACHE_VERSION whenever the shell/app layout changes materially.
 */
const CACHE_VERSION = "ravaa-drive-v4";
const PRECACHE = ["/login", "/icon-192x192.png", "/icon-512x512.png"];

const env = new URL(self.location.href).searchParams.get("env") || "prod";

/* ─── Dev mode: kill any previously registered SW and purge caches ─── */
if (env !== "prod") {
  self.addEventListener("install", () => self.skipWaiting());
  self.addEventListener("activate", (event) => {
    event.waitUntil(
      caches
        .keys()
        .then((keys) => Promise.all(keys.map((key) => caches.delete(key))))
        .then(() => self.registration.unregister())
        .catch(() => {})
    );
  });
} else {
  self.addEventListener("install", (event) => {
    event.waitUntil(
      caches
        .open(CACHE_VERSION)
        .then((cache) => cache.addAll(PRECACHE))
        .then(() => self.skipWaiting())
    );
  });

  self.addEventListener("activate", (event) => {
    event.waitUntil(
      caches
        .keys()
        .then((keys) =>
          Promise.all(
            keys
              .filter((key) => key !== CACHE_VERSION)
              .map((key) => caches.delete(key))
          )
        )
        .then(() => self.clients.claim())
    );
  });

  self.addEventListener("fetch", (event) => {
    const { request } = event;

    // Only GET requests are cacheable.
    if (request.method !== "GET") return;

    const url = new URL(request.url);

    // Never intercept cross-origin requests (leave them to the browser).
    if (url.origin !== self.location.origin) return;

    // Private data — always go to the network, never cache.
    if (url.pathname.startsWith("/api/")) return;

    // RSC/Flight data fetches — always go to the network, never cache.
    // Serving a stale payload after a rebuild crashes the Flight client.
    if (
      url.searchParams.has("_rsc") ||
      request.headers.get("RSC") ||
      request.headers.get("Next-Router-Prefetch") ||
      request.headers.get("Next-Router-Segment-Prefetch")
    ) {
      return;
    }

    // Navigations: network-first with cached shell fallback.
    if (request.mode === "navigate") {
      event.respondWith(
        fetch(request)
          .then((response) => {
            // Keep a copy of the latest HTML as the offline shell.
            const copy = response.clone();
            caches
              .open(CACHE_VERSION)
              .then((cache) => cache.put("/login", copy))
              .catch(() => {});
            return response;
          })
          .catch(async () => {
            // Offline: cached page, cached shell, or a plain error page —
            // respondWith() must ALWAYS receive a real Response.
            const hit = await caches.match(request);
            if (hit) return hit;
            const shell = await caches.match("/login");
            if (shell) return shell;
            return new Response(
              "Offline — aplikasi belum tersimpan untuk mode luring. Muat ulang saat online.",
              {
                status: 503,
                statusText: "Offline",
                headers: { "Content-Type": "text/plain; charset=utf-8" },
              }
            );
          })
      );
      return;
    }

    // Static assets: stale-while-revalidate.
    event.respondWith(
      caches.match(request).then((cached) => {
        const network = fetch(request)
          .then((response) => {
            if (response && response.ok) {
              const copy = response.clone();
              caches
                .open(CACHE_VERSION)
                .then((cache) => cache.put(request, copy))
                .catch(() => {});
            }
            return response;
          })
          // respondWith() must ALWAYS receive a real Response — when the
          // network fails and there is no cache entry, return a 503 page
          // instead of undefined (which rejects the FetchEvent).
          .catch(() => cached ?? new Response("Offline", { status: 503 }));
        return cached || network;
      })
    );
  });
}