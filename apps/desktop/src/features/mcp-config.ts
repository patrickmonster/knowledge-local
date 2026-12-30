import type { McpStatus } from '../api';

export type Client = 'Codex' | 'Claude Code' | 'Cursor';
export type Transport = 'stdio' | 'http';

export const clientFiles: Record<Client, string> = {
  Codex: '~/.codex/config.toml',
  'Claude Code': '.mcp.json',
  Cursor: '~/.cursor/mcp.json',
};

// Windows 경로의 역슬래시와 따옴표를 TOML과 JSON의 기본 문자열 문법으로 이스케이프한다.
export function mcpConfig(client: Client, transport: Transport, mcp: McpStatus, mask = false): string {
  const token = mask ? '••••••••' : mcp.token;
  if (client === 'Codex') {
    const header = '[mcp_servers.knowledge_local]';
    if (transport === 'stdio') return `${header}\ncommand = ${JSON.stringify(mcp.bridge)}`;
    return `${header}\nurl = ${JSON.stringify(mcp.url)}\nhttp_headers = { Authorization = ${JSON.stringify(`Bearer ${token}`)} }`;
  }
  const options = transport === 'stdio'
    ? { ...(client === 'Claude Code' && { type: 'stdio' }), command: mcp.bridge, args: [] }
    : { ...(client === 'Claude Code' && { type: 'http' }), url: mcp.url, headers: { Authorization: `Bearer ${token}` } };
  return JSON.stringify({ mcpServers: { knowledge_local: options } }, null, 2);
}
