import { useEffect } from "react";

/**
 * Registers the service worker so the app becomes installable (PWA)
 * and keeps an offline shell. Rendered once in the root layout.
 *
 * Port `components/providers/pwa-register.tsx`: `process.env.NODE_ENV`
 * lama diganti `import.meta.env.PROD` (Vite) — satu-satunya adaptasi.
 */
export function PwaRegister() {
  useEffect(() => {
    if (!("serviceWorker" in navigator)) return;

    // Register after the window loads so it never competes with
    // initial page resources. The env query param tells sw.js whether to
    // run in production mode or self-destruct in dev (dev server recompiles
    // constantly — caching dev assets breaks the app).
    const register = () => {
      const env = import.meta.env.PROD ? "prod" : "dev";
      navigator.serviceWorker
        .register(`/sw.js?env=${env}`, { scope: "/" })
        .catch(() => {
          // Registration is progressive enhancement — fail silently.
        });
    };

    if (document.readyState === "complete") {
      register();
    } else {
      window.addEventListener("load", register, { once: true });
    }

    return () => window.removeEventListener("load", register);
  }, []);

  return null;
}
