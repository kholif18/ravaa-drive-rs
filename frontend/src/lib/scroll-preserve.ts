/**
 * Save the current scroll position of a [data-scroll-container] element
 * into sessionStorage so it can be restored after navigating away and back.
 *
 * @param containerKey – the value of `data-scroll-container` on the element
 */
export function saveScrollPosition(containerKey: string): void {
  if (typeof window === "undefined") return;
  const el = document.querySelector(`[data-scroll-container="${containerKey}"]`);
  if (el) {
    sessionStorage.setItem(`ravaa-drive-scroll:${containerKey}`, String(el.scrollTop));
  }
}
