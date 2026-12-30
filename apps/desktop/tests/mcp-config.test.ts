import { describe, expect, it } from 'vitest';
import type { McpStatus } from '../src/api';
import { mcpConfig } from '../src/features/mcp-config';

const status: McpStatus = {
  url: 'http://127.0.0.1:8765/mcp',
  token: 'test-token',
  bridge: 'C:\\사용자\\Knowledge Local\\knowledge-mcp.exe',
  enabled: true,
};

describe('MCP 연결 설정', () => {
  it('Codex TOML 명령에 Windows 경로를 이스케이프한다', () => {
    expect(mcpConfig('Codex', 'stdio', status)).toBe('[mcp_servers.knowledge_local]\ncommand = ' + JSON.stringify(status.bridge));
  });

  it('Claude Code와 Cursor에 맞는 HTTP 구성과 토큰을 내보낸다', () => {
    const claude = JSON.parse(mcpConfig('Claude Code', 'http', status)).mcpServers.knowledge_local;
    const cursor = JSON.parse(mcpConfig('Cursor', 'http', status)).mcpServers.knowledge_local;
    expect(claude.type).toBe('http');
    expect(cursor.url).toBe(status.url);
    expect(claude.headers.Authorization).toBe('Bearer test-token');
    expect(cursor.headers.Authorization).toBe('Bearer test-token');
  });

  it('미리 보기에는 HTTP 인증 토큰을 노출하지 않는다', () => {
    expect(mcpConfig('Codex', 'http', status, true)).not.toContain(status.token);
    expect(mcpConfig('Cursor', 'http', status, true)).not.toContain(status.token);
  });
});
