export type ServerHealth = "checking" | "ok" | "unreachable" | "off";

/** Human-readable embedded-server status line for the inspector header. */
export function formatServerStatus(
  health: ServerHealth,
  port: number | null,
): string {
  const where = port !== null ? ` (127.0.0.1:${port})` : "";
  return `embedded server: ${health}${where}`;
}
