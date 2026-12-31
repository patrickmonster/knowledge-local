import { invoke } from '@tauri-apps/api/core';
import type { DecisionSuggestion, DocumentRelation, Relation } from './features/knowledgeApi';
import type { CustomMenu } from './menus';

export type Language = 'ko' | 'en';
export type Theme = 'system' | 'light' | 'dark';
export const performanceModes = ['power_saver', 'low_memory', 'balanced', 'high_performance', 'custom'] as const;
export type PerformanceMode = typeof performanceModes[number];
export type Project = {
  id: string;
  name: string;
  path: string;
  description?: string;
  remote_url?: string;
  git_remote?: string;
  branch?: string;
  git_branch?: string;
  document_count?: number;
  repositories?: string[];
  metadata?: { github_repository?: string | null };
};
export type KnowledgeDocument = {
  id: string;
  project_id: string;
  title: string;
  body: string;
  kind: string;
  status: string;
  tags: string[];
  favorite?: boolean;
  metadata?: Record<string, unknown>;
  similar_decisions?: DecisionSuggestion[];
  revision: number;
  created_at?: string;
  updated_at: string;
};
export type DocumentVersion = Pick<KnowledgeDocument, 'revision' | 'title' | 'body' | 'kind' | 'tags'> & {
  created_at?: string;
  updated_at?: string;
  action?: string;
};
export const entryKinds = ['rule', 'skill', 'memory', 'prompt', 'todo', 'issue', 'decision', 'task'] as const;
export type EntryKind = typeof entryKinds[number];
export type Entry = {
  id: string;
  project_id: string;
  kind: EntryKind;
  title: string;
  body: string;
  status: string;
  revision?: number;
  metadata?: Record<string, unknown>;
  updated_at: string;
};
export type TaskEntry = Entry & {
  similar_decisions?: import('./features/knowledgeApi').DecisionSuggestion[];
  warnings?: unknown[]; blockers?: unknown[]; context?: unknown; start_snapshot?: unknown;
  todo_id?: string | null; session_id?: string; heartbeat_at?: string | null; finished_at?: string | null;
  pull_requests?: { task_id: string; session_id: string; url: string; state: string }[];
  decision_candidates?: unknown[];
  context_feedback?: { used_sources: string[]; misleading_sources: string[]; missing_knowledge: string[] };
};
export type StructuredTaskDocument = { kind: string; title: string; body: string; status?: string };
export type Settings = {
  language?: Language;
  theme?: Theme;
  tab_limit?: number;
  custom_menus?: CustomMenu[];
  search_log_queries?: boolean;
  backup_interval_hours?: number;
  backup_retention?: number;
  performance_mode?: PerformanceMode;
  inference_threads?: number;
  embedding_batch_size?: number;
  [key: string]: unknown;
};
export type QualityDocument = Pick<KnowledgeDocument, 'id' | 'title' | 'revision'>;
export type QualityReport = {
  duplicate_documents: { count: number; documents: QualityDocument[] }[];
  similar_documents?: { score: number; documents: QualityDocument[] }[];
  stale_documents: (QualityDocument & { updated_at: string; review_at?: string | null; reason: string })[];
  broken_links: { id: string; title: string; target: string; target_id?: string | null; reason: string }[];
  decision_conflicts: { topic: string; count: number; decisions: (QualityDocument & { kind: 'document' | 'entry' })[] }[];
};
export type Backup = { name: string; path: string; size?: number; modified_at?: string };
export type IndexStatus = {
  files?: number;
  symbols?: number;
  nodes?: number;
  edges?: number;
  progress?: number;
  error?: string;
  state?: string;
  indexed?: boolean;
  status?: string;
  indexed_at?: string;
  updated_at?: string;
};
export type SearchMode = 'keyword' | 'semantic' | 'hybrid' | 'graph';
export type SearchResult = {
  id: string;
  title: string;
  body: string;
  path?: string;
  line?: number;
  score?: number;
  search_id?: string;
  kind?: string;
  source_type?: string;
  source?: { document_id?: string; path?: string; line?: number; method?: string };
  document_id?: string;
  node_id?: string;
  end_line?: number;
};
export type GraphNode = { id: string; label: string; kind: string; path?: string; line?: number; document_id?: string; signature?: string; documentation?: string };
export type GraphEdge = { source: string; target: string; kind: string };
export type Graph = { nodes: GraphNode[]; edges: GraphEdge[] };
export type Impact = { nodes?: GraphNode[]; edges?: GraphEdge[]; impacted?: GraphNode[]; incoming?: GraphNode[]; outgoing?: GraphNode[] };
export type McpStatus = { url: string; token: string; bridge: string; enabled: boolean; project_id?: string | null };
export type EmbeddingStatus = { ready: boolean; message: string; model_dir: string; indexed_chunks?: number;
  state?: string; embedding_attempts?: number; retry_at?: number; retries_exhausted?: boolean;
};

export type OAuthStatus = { public_url: string; url: string; clients: { id: string; name: string; redirect_uri: string }[] };
export type Approval = { id: string; name: string; code: string; redirect_uri: string };

type ProjectArg = { project_id: string };
type RecordArg = ProjectArg & { id: string; revision?: number };
type SaveDocumentArgs = ProjectArg & Partial<Pick<KnowledgeDocument, 'id' | 'kind' | 'tags' | 'revision' | 'favorite' | 'status' | 'metadata'>> & Pick<KnowledgeDocument, 'title' | 'body'>;
type SaveEntryArgs = ProjectArg & Partial<Pick<Entry, 'id' | 'status' | 'revision' | 'metadata'>> & Pick<Entry, 'kind' | 'title' | 'body'> & { require_unique_title?: boolean };
type Empty = Record<string, never>;

// 모든 상태 변경과 파일 접근은 공통 Tauri 명령을 거친다.
export type AiId = 'codex' | 'claude' | 'agy' | 'gemini';
export type AiStatus = {
  id: AiId; version?: string;
  state: 'aiReady' | 'aiUnknown' | 'aiSignIn' | 'aiMissing' | 'aiFailed';
};
export type AiLimits = {
  plan?: string;
  windows: Array<{ remaining: number; minutes?: number; label?: string; reset?: number; resetText?: string }>;
  report?: string;
};

type PickedFile = { title: string; text: string; image_base64?: string; binary_base64?: string } | { error: string };
export type AiExcerpt = { title: string; text: string; file?: boolean };
export type AiModel = { id: string; name: string; efforts: string[]; default_effort?: string; is_default?: boolean };
export type AiActivity = {
  index: number;
  tool: string;
  reason: 'context' | 'name' | 'trigger' | 'topic' | 'model';
  status: 'running' | 'done' | 'error' | 'stopped' | 'confirm' | 'declined';
  shell?: string; command?: string; exit_code?: number | null; output?: string; truncated?: boolean;
  preview?: { command: string; directory: string; can_remember: boolean };
  todo_id?: string; count?: number; titles?: string[]; guide?: string;
};
export type AiTurn = {
  asked_at?: string | null; answered_at?: string | null;
  question: string; excerpts: AiExcerpt[]; answer: string; follow_up?: string | null; activities?: AiActivity[];
  interruption?: 'timeout' | 'error' | null;
};
export type ChatKey = { id: string; project_id: string | null; provider: AiId };
export type ChatSummary = ChatKey & { title: string; updated_at: string; pinned?: boolean };
export type ChatTarget = Pick<ChatKey, 'id' | 'project_id'> & { turn: number };
export type TodoChat = ChatTarget & Pick<ChatSummary, 'title' | 'provider'> & { todo_id: string };
export type ChatHit = ChatSummary & ChatTarget & { field: 'title' | 'question' | 'answer'; snippet: string };
export type AiRequest = { provider: AiId; prompt: string; request: string; project_id: string | null; model?: string; effort?: string; images?: string[] };
export type SaveTurn = ChatKey & AiTurn & { request: string };

// Feature modules can extend the typed dispatch contract via module augmentation.
export interface Operations {
  search_ai_chats: [{ project_ids: string[]; include_general: boolean; limit: number; offset: number; query: string; regex: boolean; case_sensitive: boolean }, ChatHit[]];
  list_todo_chats: [{ project_id: string }, TodoChat[]];
  set_todo_chat: [{ project_id: string; todo_id: string; chat_id: string; linked: boolean }, null];
  pin_ai_chat: [ChatKey & { pinned: boolean }, null];
  list_ai_chats: [{ project_id: string | null; query?: string }, ChatSummary[]];
  get_ai_chat: [ChatKey, AiTurn[]];
  save_ai_turn: [SaveTurn, ChatSummary];
  delete_ai_chat: [ChatKey, null];
  ai_status: [Empty, AiStatus[]];
  ai_login: [{ provider: AiId; request: string }, AiStatus];
  ai_cancel_login: [{ request: string }, null];
  ai_limits: [{ provider: AiId }, AiLimits];
  ai_models: [{ provider: AiId }, AiModel[]];
  ai_attach_file: [Empty, PickedFile[] | null];
  ai_paste_file: [{ name: string; data_base64: string }, PickedFile[]];
  ai_cancel: [{ request: string }, null];
  ai_confirm: [{ request: string; index: number; approve: boolean; allow_chat?: boolean }, boolean];
  ai_terminal_access: [{ project_id: string; chat_id: string; revoke?: boolean }, boolean];
  choose_project: [Empty, Project | null];
  update_project: [ProjectArg & { name: string }, Project];
  delete_project: [ProjectArg, unknown];
  purge_document: [RecordArg, unknown];
  save_menu: [CustomMenu, CustomMenu];
  delete_menu: [{ id: string }, unknown];
  get_activity: [Empty, { changes: number; approvals: Approval[] }];
  get_oauth: [Empty, OAuthStatus];
  set_public_url: [{ public_url: string }, OAuthStatus];
  create_oauth_client: [{ name: string; redirect_uri: string }, { client_id: string; client_secret: string }];
  delete_oauth_client: [{ id: string }, OAuthStatus];
  decide_oauth: [{ id: string; approve: boolean }, unknown];
  list_projects: [Empty, Project[]];
  get_project: [ProjectArg, Project];
  list_documents: [ProjectArg & { query?: string; trash?: boolean; literal?: boolean; favorite?: boolean; kind?: string; tag?: string; status?: string; author?: string; area_id?: string; updated_since?: string; updated_until?: string; limit?: number; offset?: number }, KnowledgeDocument[]];
  get_document: [RecordArg, KnowledgeDocument];
  save_document: [SaveDocumentArgs, KnowledgeDocument];
  delete_document: [RecordArg, unknown];
  restore_document: [RecordArg, KnowledgeDocument];
  document_history: [RecordArg, DocumentVersion[]];
  restore_version: [RecordArg & { revision: number; expected_revision?: number }, KnowledgeDocument];
  list_tags: [ProjectArg, Array<{ tag: string; count: number }>];
  get_document_links: [RecordArg, { links: KnowledgeDocument[]; backlinks: KnowledgeDocument[]; unresolved: string[]; explicit_link_ids?: string[]; relations?: DocumentRelation[] }];
  link_documents: [RecordArg & { target_id: string; relation?: Relation }, unknown];
  unlink_documents: [RecordArg & { target_id: string }, unknown];
  list_entries: [ProjectArg & { kind: EntryKind; query?: string; limit?: number; offset?: number }, Entry[]];
  get_entry: [RecordArg, Entry];
  save_entry: [SaveEntryArgs, Entry];
  delete_entry: [RecordArg, unknown];
  start_task: [ProjectArg & { title: string; body?: string; request_key?: string; branch?: string; paths?: string[]; todo_id?: string; related_project_ids?: string[] }, TaskEntry];
  finish_task: [RecordArg & { body: string; status?: string; session_id?: string; documents?: StructuredTaskDocument[];
    pull_requests?: string[]; decisions?: string; used_sources?: string[]; misleading_sources?: string[]; missing_knowledge?: string[] }, TaskEntry];
  resume_task: [RecordArg & { takeover_session_id?: string }, TaskEntry];
  get_task_run: [RecordArg & { include_start_projects?: boolean }, TaskEntry];
  get_settings: [Empty, Settings];
  save_settings: [Settings, Settings];
  backup: [Empty, { path: string }];
  list_backups: [Empty, Backup[]];
  restore_backup: [{ name: string }, { path: string; safety_backup?: string }];
  export_project: [ProjectArg & { markdown?: boolean }, string | null];
  import_project: [ProjectArg & { language?: Language }, Record<string, unknown> | null];
  sync_guides: [ProjectArg, { files: string[] }];
  index_project: [ProjectArg, IndexStatus];
  get_index_status: [ProjectArg, IndexStatus | null];
  pause_index: [ProjectArg, IndexStatus];
  cancel_index: [ProjectArg, IndexStatus];
  resume_index: [ProjectArg, IndexStatus];
  get_search_stats: [ProjectArg, { searches: number; failed: number; helpful: number; avg_ms: number; p95_ms: number }];
  quality_report: [ProjectArg, QualityReport];
  submit_feedback: [ProjectArg & { search_id: string; helpful: boolean }, unknown];
  search: [ProjectArg & { query: string; mode: SearchMode }, SearchResult[]];
  import_graphify: [ProjectArg, IndexStatus | null];
  get_graph: [ProjectArg & { query?: string; node_id?: string; depth?: number; limit?: number }, Graph];
  analyze_impact: [ProjectArg & { node_id: string }, Impact];
  get_mcp_status: [Empty, McpStatus];
  set_mcp_access: [{ project_id: string | null }, unknown];
  get_embedding_status: [{ project_id?: string }, EmbeddingStatus];
  prepare_model: [Empty, unknown];
  app_version: [Empty, { version: string; installed: boolean }];
  check_update: [Empty, string | null];
  install_update: [{ version: string }, never];
  get_autostart: [Empty, boolean];
  set_autostart: [{ enabled: boolean }, boolean];
  get_file_context: [ProjectArg & { path: string; line?: number; limit?: number }, { path: string; nodes: GraphNode[]; chunks: SearchResult[] }];
};

export function dispatch<K extends keyof Operations>(op: K, args: Operations[K][0]): Promise<Operations[K][1]> {
  return invoke('dispatch', { op, args });
}

export function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'string') return error;
  if (error && typeof error === 'object' && 'message' in error) return String(error.message);
  return String(error);
}
