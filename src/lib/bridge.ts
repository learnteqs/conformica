/**
 * Trust gate for the stage→inspector postMessage bridge (FR-LCH-02 / FR-S12-02).
 *
 * The wrapper frame and the nested SCO share ONE origin (the content scheme —
 * see the 2026-06-08 SPIKE in docs/decisions.md), so an `event.origin` check
 * ALONE is forgeable: a hostile SCO could `top.postMessage` a fake batch of
 * captured calls from the same origin and poison the canonical verdict
 * (Prime Directive 1). The defence is to additionally pin the message *source*
 * to the wrapper's own `Window` — a browser-stamped identity a grandchild SCO
 * can never make its message carry. Both clauses must hold.
 *
 * Pure and dependency-free so the forgery-rejection is unit-testable without a
 * DOM (`src/lib/bridge.test.ts`); `App.tsx` calls it from the `message` handler.
 */
export function isTrustedCaptureMessage(
  source: MessageEventSource | null,
  origin: string,
  wrapper: Window | null | undefined,
  contentOrigin: string | null,
): boolean {
  // No stage mounted yet, or the content origin hasn't resolved — trust nothing.
  if (!wrapper || !contentOrigin) return false;
  // Exact equality on both: identity of the wrapper window AND an exact origin
  // string (never a prefix/`startsWith`, which `content://localhost.evil` would
  // pass).
  return source === wrapper && origin === contentOrigin;
}
