import { expect, test } from '@playwright/test';
import type { ChatSummary, AiActivity, AiTurn, SaveTurn, Entry, KnowledgeDocument, QualityReport, Settings } from '../../src/api';

test.beforeEach(async ({ page }) => {
  // 운영 IPC와 같은 호출 형태로 사용자 흐름을 검증한다.
  await page.addInitScript(() => {
    const repositories: string[] = [];
    const project = { id: 'project', name: '한글 프로젝트', path: 'C:\\작업 폴더\\지식' };
    let projects: typeof project[] = [];
    let documents: (KnowledgeDocument & { deleted?: boolean })[] = [];
    let settings: Settings = {};
    let history: KnowledgeDocument[] = [];
    const graphNode = { id: 'symbol-main', kind: 'function', label: 'greet', path: 'src/main.rs', line: 8 };
    const graphFile = { id: 'file-main', kind: 'file', label: 'main.rs', path: 'src/main.rs' };
    const updated = '2026-01-01T00:00:00Z';
    const decision: Entry = { id: 'decision', project_id: project.id, kind: 'decision', title: 'SQLite 적용', body: 'SQLite로 저장합니다.', status: 'active', updated_at: updated };
    const todos: Entry[] = [
      { id: 'active-todo', project_id: project.id, kind: 'todo', title: '진행 항목', body: '', status: 'in_progress', updated_at: updated },
      { id: 'done-todo', project_id: project.id, kind: 'todo', title: '완료 항목', body: '', status: 'completed', metadata: { resolution: 'done', completed_at: updated }, updated_at: updated },
      { id: 'dropped-todo', project_id: project.id, kind: 'todo', title: '폐기 항목', body: '', status: 'completed', metadata: { resolution: 'dropped', resolution_note: '범위 제외', completed_at: updated }, updated_at: updated },
    ];
    const first = { id: 'original', title: '데이터 저장 규격', revision: 3 };
    const second = { id: 'copy', title: '저장 규격 사본', revision: 1 };
    const similar = { id: 'similar', title: '데이터 저장 규격 개정안', revision: 2 };
    const quality: QualityReport = {
      duplicate_documents: [{ count: 2, documents: [first, second] }],
      similar_documents: [{ score: 0.91, documents: [first, similar] }],
      stale_documents: [{ ...first, updated_at: updated, review_at: '2026-06-30', reason: 'review_due' }],
      broken_links: [{ id: first.id, title: first.title, target: '사라진 문서', reason: 'missing_wiki_target' }],
      decision_conflicts: [{ topic: 'storage', count: 2, decisions: [{ id: decision.id, title: decision.title, revision: 1, kind: 'entry' }, { ...first, kind: 'document' }] }],
    };
    const chats: Array<ChatSummary & { turns: AiTurn[] }> = JSON.parse(sessionStorage.getItem('testChats') ?? '[]');
    const links = new Map<string, string>();
    const requests: { op: string; args: Record<string, unknown> }[] = [];
    const local = window as unknown as Record<string, unknown>;
    local.testRequests = requests;
    const streams = new Map<string, { finish: () => void; cancel: () => void; timeout: () => void }>();
    local.finishStream = (question: string) => streams.get(question)?.finish();
    local.timeoutStream = (question: string) => streams.get(question)?.timeout();
    local.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      unregisterCallback: () => {},
      async invoke(command: string, input: { onDelta?: { onmessage: (chunk: string | AiActivity) => void }; op: string; args: Record<string, unknown> }) {
        if (command !== 'dispatch' && command !== 'ai_ask') throw new Error(`잘못된 IPC 명령 ${command}`);
        const op = command === 'ai_ask' ? command : input.op;
        const { args } = input;
        requests.push({ op, args });
        switch (op) {
          case 'search_ai_chats':
            return chats.flatMap(({ turns, ...chat }) => {
              if (chat.project_id ? !(args.project_ids as string[]).includes(chat.project_id) : !args.include_general) return [];
              return turns.flatMap(({ question, answer }, turn) => {
                const matches = (text: string) => text.toLowerCase().includes(String(args.query).toLowerCase());
                if (matches(question)) return [{ ...chat, turn, field: 'question', snippet: question }];
                if (matches(answer)) return [{ ...chat, turn, field: 'answer', snippet: answer }];
                return [];
              });
            }).slice(Number(args.offset), Number(args.offset) + Number(args.limit));
          case 'set_todo_chat':
            if (args.linked) links.set(String(args.todo_id), String(args.chat_id));
            else links.delete(String(args.todo_id));
            return null;
          case 'list_todo_chats': return Array.from(links, ([todo_id, id]) => {
            const chat = chats.find(c => c.id === id && c.project_id === args.project_id)!;
            return { id, todo_id, project_id: chat.project_id, title: chat.title, provider: chat.provider, turn: chat.turns.length - 1 };
          });
          case 'list_ai_chats': return chats.filter((chat) => chat.project_id === args.project_id)
            .map(({ id, project_id, provider, title, updated_at }) => ({ id, project_id, provider, title, updated_at }));
          case 'get_ai_chat': return chats.find((chat) => chat.id === args.id)?.turns;
          case 'save_ai_turn': {
            if (local.failSave) { local.failSave = false; throw new Error('save failed'); }
            const { id, project_id, provider, question, excerpts, answer, follow_up, activities, interruption } = args as SaveTurn;
            const index = chats.findIndex((chat) => chat.id === id);
            const previous = index >= 0 ? chats.splice(index, 1)[0] : undefined;
            const summary = { id, project_id, provider, title: previous?.title ?? question, updated_at: new Date().toISOString() };
            chats.unshift({ ...summary, turns: [...(previous?.turns ?? []), { question, excerpts, answer, follow_up, activities, interruption }] });
            sessionStorage.setItem('testChats', JSON.stringify(chats));
            return summary;
          }
          case 'delete_ai_chat': {
            chats.splice(chats.findIndex((chat) => chat.id === args.id), 1);
            sessionStorage.setItem('testChats', JSON.stringify(chats));
            return null;
          }
          case 'ai_login':
            if (args.provider !== 'claude') throw new Error('wrong provider');
            await new Promise<void>((resolve, reject) => {
              local.finishLogin = resolve;
              local.cancelLogin = () => reject('aiCancelled');
            });
            local.claudeSignedOut = false;
            return { id: 'claude', state: 'aiReady', version: '2.1.358' };
          case 'ai_cancel_login': (local.cancelLogin as () => void)(); return null;
          case 'ai_status': return sessionStorage.getItem('noCli') ? [] : local.testProviders ?? [
            { id: 'codex', state: 'aiReady', version: '0.180.0' },
            { id: 'claude', state: local.claudeSignedOut ? 'aiSignIn' : 'aiReady', version: '2.1.358' },
            { id: 'agy', state: 'aiMissing' },
          ];
          case 'ai_limits': return { windows: args.provider === 'codex' ? [
            { minutes: 300, remaining: 0, reset: 1799205777 }, { minutes: 10080, remaining: 42 },
          ] : [] };
          case 'ai_models': return args.provider === 'codex'
            ? [{ id: 'test-model', name: 'Test Model', efforts: ['high', 'xhigh'], default_effort: 'high', is_default: true }]
            : [];
          case 'ai_attach_file': return local.nextFiles ?? (local.nextAttachment ? [local.nextAttachment] : null);
          case 'ai_paste_file': {
            const title = String(args.name);
            const data = String(args.data_base64);
            if (title === 'broken.zip') throw new Error('압축 파일 오류');
            if (title.endsWith('.png')) return [{ title, text: '[Image]', image_base64: data }];
            const text = new TextDecoder().decode(Uint8Array.from(atob(data), c => c.charCodeAt(0)));
            return [{ title, text }];
          }
          case 'ai_cancel': {
            const call = requests.find(item => item.op === 'ai_ask' && item.args.request === args.request);
            streams.get(JSON.parse(String(call?.args.prompt)).question)?.cancel();
            return null;
          }
          case 'ai_terminal_access':
            if (args.revoke) local.terminalGranted = false;
            return !!local.terminalGranted;
          case 'ai_confirm':
            if (args.approve && args.allow_chat) local.terminalGranted = true;
            return true;
          case 'ai_ask': {
            if (local.streamAi) {
              const { question } = JSON.parse(String(args.prompt));
              const activities: AiActivity[] = [];
              if (args.project_id) {
                activities.push({ index: 0, tool: 'list_rules', reason: 'context', status: 'done', count: 1, titles: ['한국어로 답변'] });
                activities.push({ index: 1, tool: 'get_skill', reason: 'topic', status: 'done', count: 1, titles: ['배포 점검'], guide: '체크리스트를 작성하세요.' });
                for (const item of activities) input.onDelta!.onmessage(item);
                input.onDelta!.onmessage(local.confirmTerminal
                  ? { index: 2, tool: 'run_terminal', reason: 'model', status: 'confirm', shell: 'zsh',
                      preview: { directory: '/project/sample', command: 'cat notes.txt | head -n 5', can_remember: true } }
                  : (window as unknown as { confirmDelete?: boolean }).confirmDelete
                  ? { index: 2, tool: 'delete_todo', reason: 'model', status: 'confirm', titles: ['우유 사기'] }
                  : { index: 2, tool: 'search_knowledge', reason: 'model', status: 'running' });
              }
              return new Promise((resolve, reject) => {
                streams.set(question, {
                  finish: () => {
                    if (args.project_id) activities.push({ index: 2, tool: 'search_knowledge', reason: 'model', status: 'done', count: 2 });
                    resolve({ answer: question + ' 최종 답변', activities });
                  },
                  cancel: () => reject('aiCancelled'),
                  timeout: () => {
                    input.onDelta!.onmessage(' 마지막 줄\n<kl-ne');
                    reject('aiTimeout');
                  },
                });
                input.onDelta!.onmessage(question);
                input.onDelta!.onmessage(' 출력 중');
              });
            }
            if (local.pauseAi) await new Promise<void>((resolve) => { local.releaseAi = resolve; });
            return { answer: local.reply ?? String(args.provider) + ' 답변', activities: [] };
          }
          case 'list_projects': return projects;
          case 'get_activity': return { changes: 0, approvals: [] };
          case 'save_menu': settings = { ...settings, custom_menus: [...(settings.custom_menus ?? []), args as never] }; return args;
          case 'delete_menu': settings = { ...settings, custom_menus: settings.custom_menus?.filter((menu) => menu.id !== args.id) }; return {};
          case 'get_oauth': return { public_url: '', url: 'http://127.0.0.1:8765/mcp', clients: [] };
          case 'create_oauth_client': return { client_id: 'kl-test', client_secret: 'secret-test' };
          case 'choose_project': projects = [project]; return project;
          case 'get_project': return { ...project, document_count: documents.length, repositories };
          case 'list_project_upstreams': return [];
          case 'add_project_repository': repositories.push(String(args.repository)); return {};
          case 'remove_project_repository': repositories.splice(repositories.indexOf(String(args.repository)), 1); return {};
          case 'export_project': return args.markdown ? 'knowledge.zip' : 'knowledge.json';
          case 'get_usage_stats': return {
            daily: [{ day: '2026-12-31', calls: 2, views: 9, searches: 1, documents: 1 }],
            tools: [{ label: 'get_document', count: 2 }], documents: [], misses: [], query_logging: false,
            todos: { total: 4, completed: 1, average_days: 2, backlog: [] },
          };
          case 'get_index_status': return null;
          case 'import_graphify': return { state: 'ready', nodes: 2, edges: 1 };
          case 'get_graph': return { nodes: [graphNode, graphFile], edges: [{ source: graphFile.id, target: graphNode.id, kind: 'contains' }] };
          case 'analyze_impact': return { impacted: [graphFile] };
          case 'get_file_context': return { path: graphNode.path, nodes: [graphNode], chunks: [{ id: 'code', title: 'greet', body: 'fn greet() {}', line: 8 }] };
          case 'get_mcp_status': return { enabled: true, token: 'fixture-token', bridge: 'knowledge-mcp.exe', url: 'http://127.0.0.1:8765/mcp' };
          case 'get_settings': return settings;
          case 'save_settings': settings = { ...settings, ...args }; return settings;
          case 'get_embedding_status': return { ready: false, message: '모델 준비 필요', model_dir: 'C:\\모델' };
          case 'app_version': return { version: '0.2.10', installed: true };
          case 'check_update':
            if (local.nextUpdate === 'offline') throw Error('offline');
            return local.nextUpdate ?? null;
          case 'install_update': throw Error('signature rejected');
          case 'get_autostart': return false;
          case 'get_search_stats': return { searches: 0, failed: 0, helpful: 0, avg_ms: 0, p95_ms: 0 };
          case 'quality_report': {
            if (args.project_id !== project.id) throw new Error('요청에 프로젝트 ID가 필요합니다.');
            return quality;
          }
          case 'list_entries': return JSON.parse(sessionStorage.getItem('testSkills') ?? '[]')
            .filter((item: Entry) => item.kind === args.kind && item.project_id === args.project_id);
          case 'save_entry': {
            if (args.kind !== 'skill') throw new Error('Unexpected save');
            const skills: Entry[] = JSON.parse(sessionStorage.getItem('testSkills') ?? '[]');
            if (args.require_unique_title && skills.some(item => item.title === args.title)) throw 'skillTitleExists';
            const saved = { ...args, id: crypto.randomUUID(), updated_at: updated };
            sessionStorage.setItem('testSkills', JSON.stringify([...skills, saved]));
            return saved;
          }
          case 'list_todos': return todos.filter(({ status, metadata }) =>
            (args.status === 'active' ? status !== 'completed' : args.status === 'completed' ? status === 'completed' : true) &&
            (!args.resolution || metadata?.resolution === args.resolution));
          case 'get_entry': if (args.project_id === project.id) return [decision, ...todos].find(({ id }) => id === args.id); break;
          case 'list_backups': return [];
          case 'list_documents': return documents.filter((doc) => Boolean(doc.deleted) === Boolean(args.trash));
          case 'list_tags': return [];
          case 'get_document': return documents.find((doc) => doc.id === args.id);
          case 'list_due_rechecks':
          case 'get_document_reviews':
          case 'get_document_templates': return [];
          case 'get_document_links': return { links: [], backlinks: [], unresolved: [] };
          case 'document_history': return history;
          case 'search_report': return { requested_mode: args.mode, actual_mode: args.mode, search_id: 'query',
            diagnostics: { elapsed_ms: 1 }, hits: documents.filter((doc) => !doc.deleted && doc.title.includes(String(args.query)))
              .map((doc) => ({ ...doc, source_type: 'document', document_id: doc.id, search_id: 'query' })) };
          case 'rate_retrieval_result': return {};
          case 'search': return documents.filter((doc) => !doc.deleted && doc.title.includes(String(args.query)))
            .map((doc) => ({ ...doc, source_type: 'document', document_id: doc.id, search_id: 'query' }));
          case 'submit_feedback': return {};
          case 'save_document': {
            const saved = { ...args, id: 'document', revision: history.length + 1, updated_at: '2026-12-30T00:00:00Z' } as KnowledgeDocument;
            documents = [saved];
            history = [saved, ...history];
            return saved;
          }
          case 'delete_document': documents = documents.map((doc) => ({ ...doc, deleted: true })); return null;
          case 'restore_document': documents = documents.map((doc) => ({ ...doc, deleted: false })); return documents[0];
          default: throw new Error(`처리할 수 없는 IPC 연산 ${op}`);
        }
        throw new Error('항목을 찾을 수 없습니다.');
      },
    };
  });
});

test('프로젝트 등록부터 문서 검색과 복원까지 연결한다', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('heading', { name: '프로젝트 폴더를 연결하세요' })).toBeVisible();
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await expect(page.getByText('한글 프로젝트').first()).toBeVisible();
  await page.getByRole('button', { name: '새 문서', exact: true }).first().click();
  await page.getByRole('textbox', { name: '제목', exact: true }).fill('로컬 지식 메모');
  await page.getByRole('textbox', { name: '본문', exact: true }).fill('## 프로젝트 문서\n\n지식베이스 기록');
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.getByRole('heading', { name: '프로젝트 문서' })).toBeVisible();
  await page.getByRole('button', { name: '버전 기록', exact: true }).click();
  await expect(page.getByRole('dialog').getByText('버전 1')).toBeVisible();
  await page.getByRole('dialog').getByRole('button', { name: '닫기', exact: true }).first().click();
  await page.getByRole('button', { name: '통합 검색', exact: true }).first().click();
  await page.getByRole('textbox', { name: '문서, 코드, 대화 기록에서 검색…' }).fill('지식');
  await page.getByRole('button', { name: '검색', exact: true }).click();
  await expect(page.getByRole('heading', { name: '로컬 지식 메모' })).toBeVisible();
  await page.getByRole('button', { name: '도움이 됨', exact: true }).click();
  await expect(page.getByRole('button', { name: '도움이 됨', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: '문서 열기', exact: true }).click();
  await page.getByRole('button', { name: '삭제', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '삭제', exact: true }).click();
  await page.getByRole('button', { name: '휴지통', exact: true }).click();
  await page.getByRole('button', { name: '복원', exact: true }).click();
  await expect(page.getByText('복원했습니다.')).toBeVisible();
  await page.getByRole('button', { name: '전체', exact: true }).click();
  await expect(page.getByRole('heading', { name: '로컬 지식 메모' })).toBeVisible();
});

test('외부 갱신 응답보다 먼저 편집하면 초안과 기준 버전을 유지하고 명시적으로 다시 읽는다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '새 문서', exact: true }).first().click();
  await page.getByRole('textbox', { name: '제목', exact: true }).fill('첫 문서');
  const save = page.getByRole('button', { name: '저장', exact: true });
  await save.click();
  await page.getByRole('button', { name: '편집', exact: true }).click();
  await page.evaluate(() => {
    const local = window as unknown as {
      reply?: () => void;
      __TAURI_INTERNALS__: { invoke: (cmd: string, input: { op: string; args: { revision?: number } }) => Promise<unknown> };
    };
    const original = local.__TAURI_INTERNALS__.invoke;
    local.__TAURI_INTERNALS__.invoke = async (cmd, input) => {
      if (input.op === 'get_activity') return { changes: 1, approvals: [] };
      if (input.op === 'get_document') {
        if (!local.reply) await new Promise<void>(resolve => { local.reply = resolve; });
        return { ...await original(cmd, input) as KnowledgeDocument, body: '외부 변경', revision: 2 };
      }
      if (input.op === 'save_document' && input.args.revision === 1) throw Error('revision conflict');
      return original(cmd, input);
    };
  });
  await page.waitForFunction(() => 'reply' in window);
  const body = page.getByRole('textbox', { name: '본문', exact: true });
  await body.fill('작성 중인 초안');
  await page.evaluate(() => {
    (window as unknown as { reply: () => void }).reply();
    return new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
  });
  await expect(body).toHaveValue('작성 중인 초안');
  await save.click();
  await page.getByRole('button', { name: '최신 버전 불러오기' }).click();
  await page.getByRole('dialog').getByRole('button', { name: '변경사항 버리기' }).click();
  await expect(body).toHaveValue('외부 변경');
});

test('작성 중 이탈을 확인하고 영어와 다크 테마를 즉시 적용한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '새 문서', exact: true }).first().click();
  await page.getByRole('textbox', { name: '제목', exact: true }).fill('저장 전 편집');
  await page.getByRole('button', { name: '설정', exact: true }).click();
  await expect(page.getByRole('dialog', { name: '저장되지 않은 변경사항이 있습니다.' })).toBeVisible();
  await page.getByRole('button', { name: '변경사항 버리기', exact: true }).click();
  await page.getByRole('combobox', { name: '언어', exact: true }).selectOption('en');
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Dark', exact: true }).click();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
});

test('그래프의 노드 상세·소스와 MCP 구성 미리 보기를 연다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '지식 그래프', exact: true }).click();
  await expect(page.getByLabel('지식 그래프', { exact: true }).locator('canvas').first()).toBeVisible();
  await page.getByRole('button', { name: 'Graphify 가져오기', exact: true }).click();
  await expect(page.getByText('Graphify 그래프를 가져왔습니다.')).toBeVisible();
  await page.getByText('노드 (2)').click();
  await page.getByRole('button', { name: 'greet', exact: true }).click();
  await page.getByRole('button', { name: '변경 영향 분석', exact: true }).click();
  await expect(page.locator('.affected-nodes').getByRole('button', { name: 'main.rs' })).toBeVisible();
  await page.getByRole('button', { name: '소스 미리 보기', exact: true }).click();
  await expect(page.getByRole('dialog').getByText('fn greet() {}')).toBeVisible();
  await page.getByRole('dialog').getByRole('button', { name: '닫기', exact: true }).click();
  await page.getByRole('button', { name: 'MCP 연결', exact: true }).click();
  await expect(page.getByText('~/.codex/config.toml')).toBeVisible();
  await page.getByRole('combobox', { name: '연결 방식' }).selectOption('http');
  await page.getByRole('button', { name: 'Cursor', exact: true }).click();
  await expect(page.locator('.config-code')).toContainText('Bearer ••••••••');
  await expect(page.locator('.config-code')).not.toContainText('fixture-token');
});

test('검색어 기록은 직접 켰을 때만 활성화된다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '설정', exact: true }).click();
  const optIn = page.getByRole('checkbox', { name: /검색어 기록/ });
  await expect(optIn).not.toBeChecked();
  await optIn.check();
  await expect(optIn).toBeChecked();
  await optIn.uncheck();
  await expect(optIn).not.toBeChecked();
});

test('성능 모드를 전환하고 범위 내 사용자 지정 값만 저장한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '설정', exact: true }).click();
  const performance = page.getByRole('region', { name: '성능 모드' });
  const mode = performance.getByRole('combobox', { name: '성능 모드' });
  const threads = performance.getByRole('spinbutton', { name: '추론 스레드 수' });
  const batch = performance.getByRole('spinbutton', { name: '임베딩 배치 크기' });
  const save = performance.getByRole('button', { name: '저장', exact: true });
  await expect(mode).toHaveValue('balanced');
  await expect(threads).toHaveCount(0);
  await mode.selectOption('custom');
  await expect(threads).toHaveValue('3');
  await expect(batch).toHaveValue('4');
  await threads.fill('17');
  await expect(save).toBeDisabled();
  await threads.fill('12');
  await batch.fill('9');
  await expect(save).toBeDisabled();
  await batch.fill('8');
  await save.click();
  await expect(page.getByText('저장했습니다.')).toBeVisible();
  await mode.selectOption('low_memory');
  await expect(batch).toHaveCount(0);
  await save.click();
  await expect(save).toBeDisabled();
  const saved = await page.evaluate(() => {
    const local = window as unknown as { testRequests: { op: string; args: unknown }[] };
    return local.testRequests.filter((request) => request.op === 'save_settings').map((request) => request.args);
  });
  expect(saved).toEqual([
    { performance_mode: 'custom', inference_threads: 12, embedding_batch_size: 8 },
    { performance_mode: 'low_memory' },
  ]);
  await mode.selectOption('custom');
  await expect(threads).toHaveValue('12');
  await expect(batch).toHaveValue('8');
  await page.getByRole('combobox', { name: '언어', exact: true }).selectOption('en');
  await expect(page.getByRole('region', { name: 'Performance mode' })).toBeVisible();
});

test('품질 보고서 5가지 유형과 한국어·영어 표시, 기술 결정 이동을 확인한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '대시보드', exact: true }).click();
  await page.getByRole('button', { name: '품질 보고서' }).click();
  const report = page.getByRole('dialog', { name: '품질 보고서' });
  await report.locator('summary').filter({ hasText: '중복 문서' }).click();
  await expect(report.getByRole('button', { name: '저장 규격 사본' })).toBeVisible();
  await report.locator('summary').filter({ hasText: '유사 문서' }).click();
  await expect(report.getByRole('heading', { name: '유사도 91%' })).toBeVisible();
  await report.locator('summary').filter({ hasText: '재검토 대상' }).click();
  await expect(report.getByText('예정된 재검토일이 지났습니다.')).toBeVisible();
  await report.locator('summary').filter({ hasText: '끊어진 링크' }).click();
  await expect(report.getByText('대상 문서 · 사라진 문서')).toBeVisible();
  await report.locator('summary').filter({ hasText: '기술 결정 충돌 후보' }).click();
  await report.getByRole('button', { name: 'SQLite 적용' }).click();
  await expect(page.getByRole('heading', { name: 'SQLite 적용' })).toBeVisible();
  await page.getByRole('button', { name: '설정', exact: true }).click();
  await page.getByRole('combobox', { name: '언어', exact: true }).selectOption('en');
  await page.getByRole('button', { name: 'Overview', exact: true }).click();
  await page.getByRole('button', { name: 'Quality report' }).click();
  const englishReport = page.getByRole('dialog', { name: 'Quality report' });
  await englishReport.locator('summary').filter({ hasText: 'Broken links' }).click();
  await expect(englishReport.getByText('There is no document with this title.')).toBeVisible();
});

test('사용자 정의 메뉴를 추가하고 필드가 있는 항목을 저장한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '메뉴 추가', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '메뉴 추가' });
  await dialog.getByRole('textbox', { name: '메뉴 이름' }).fill('고객');
  await dialog.getByRole('button', { name: '필드 추가' }).click();
  await dialog.getByRole('textbox', { name: '필드 이름 1' }).fill('담당자');
  await dialog.getByRole('textbox', { name: '본문 템플릿' }).fill('## 상담 기록');
  await dialog.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.getByRole('heading', { name: '고객', exact: true })).toBeVisible();
  await page.getByRole('button', { name: '새 문서', exact: true }).first().click();
  await page.getByRole('textbox', { name: '제목', exact: true }).fill('첫 고객');
  await page.getByRole('textbox', { name: '담당자' }).fill('김 담당');
  await expect(page.getByRole('textbox', { name: '본문', exact: true })).toHaveValue('## 상담 기록');
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.getByRole('button', { name: /첫 고객.*김 담당/ })).toBeVisible();
  const saved = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: Record<string, unknown> }[] })
    .testRequests.find((request) => request.op === 'save_document')?.args);
  expect(saved?.body).toBe('---\n담당자: 김 담당\n---\n\n## 상담 기록');
  expect(String(saved?.kind)).toMatch(/^menu:/);
  await page.getByRole('button', { name: '메뉴 삭제', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '삭제', exact: true }).click();
  await expect(page.getByRole('button', { name: '고객', exact: true })).toHaveCount(0);
});

test('Gemini용 OAuth 클라이언트를 만든다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'MCP 연결', exact: true }).click();
  await page.getByRole('textbox', { name: '리디렉션 URI' }).fill('https://oauth-redirect.googleusercontent.com/r/user');
  await page.getByRole('button', { name: '클라이언트 만들기' }).click();
  await expect(page.getByText('secret-test')).toBeVisible();
});

test('연결 요청을 승인하고 작업 이력을 수정·삭제한다', async ({ page }) => {
  await page.addInitScript(() => {
    const local = window as unknown as { testRequests: { op: string; args: Record<string, unknown> }[]; __TAURI_INTERNALS__: { invoke: (command: string, input: { op: string; args: Record<string, unknown> }) => Promise<unknown> } };
    const original = local.__TAURI_INTERNALS__.invoke;
    let approvals = [{ id: 'request', name: 'Gemini', code: 'AB12CD', redirect_uri: 'https://oauth-redirect.googleusercontent.com/r/user' }];
    let entry = { id: 'run', project_id: 'project', kind: 'task', title: '이전 작업', body: '내용', status: 'completed', revision: 2, updated_at: '2026-01-01T00:00:00Z' };
    local.__TAURI_INTERNALS__.invoke = async (command, input) => {
      const { op, args } = input;
      if (!['get_activity', 'decide_oauth', 'list_entries', 'save_entry', 'delete_entry', 'get_task_run'].includes(op)) return original(command, input);
      local.testRequests.push({ op, args });
      if (op === 'get_activity') return { changes: 0, approvals };
      if (op === 'decide_oauth') approvals = [];
      if (op === 'list_entries') return [entry];
      if (op === 'get_task_run') return entry;
      if (op === 'save_entry') { entry = { ...entry, title: String(args.title), revision: 3 }; return entry; }
      return {};
    };
  });
  await page.goto('/');
  const dialog = page.getByRole('dialog', { name: '새 연결 요청' });
  await expect(dialog.getByText('AB12CD')).toBeVisible();
  await dialog.getByRole('button', { name: '승인', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '작업 이력', exact: true }).click();
  await page.getByRole('button', { name: '편집', exact: true }).click();
  await page.getByRole('textbox', { name: '제목', exact: true }).fill('고친 작업');
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.getByRole('button', { name: /고친 작업/ })).toBeVisible();
  await page.getByRole('button', { name: '삭제', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '삭제', exact: true }).click();
  await expect(page.getByRole('button', { name: /고친 작업/ })).toHaveCount(0);
  const requests = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: Record<string, unknown> }[] }).testRequests);
  expect(requests.find((request) => request.op === 'decide_oauth')?.args).toEqual({ id: 'request', approve: true });
  expect(requests.find((request) => request.op === 'save_entry')?.args.revision).toBe(2);
});

test('자동 확인, 설치 취소와 실패, 자동 확인 해제 후 수동 확인', async ({ page }) => {
  await page.addInitScript(() => { Object.assign(window, { nextUpdate: '0.2.11' }); });
  await page.goto('/');
  await page.getByRole('button', { name: '새 버전 · v0.2.11' }).click();
  await expect(page.getByText('앱 업데이트 · v0.2.10')).toBeVisible();
  const install = page.getByRole('button', { name: '설치 후 재시작', exact: true });
  await install.click();
  await page.getByRole('button', { name: '취소', exact: true }).click();
  const requests = () => page.evaluate(() => (window as unknown as { testRequests: { op: string; args: unknown }[] }).testRequests);
  expect((await requests()).some(({ op }) => op === 'install_update')).toBe(false);
  await install.click();
  await page.getByRole('dialog').getByRole('button', { name: '설치 후 재시작' }).click();
  await expect(page.getByText(/업데이트하지 못했습니다/)).toBeVisible();
  expect(await requests()).toContainEqual({ op: 'install_update', args: { version: '0.2.11' } });
  await page.getByRole('switch', { name: '자동으로 업데이트 확인' }).click();
  await page.reload();
  await page.getByRole('button', { name: '설정', exact: true }).click();
  await expect(page.getByRole('switch', { name: '자동으로 업데이트 확인' })).not.toBeChecked();
  expect((await requests()).some(({ op }) => op === 'check_update')).toBe(false);
  await page.evaluate(() => { Object.assign(window, { nextUpdate: null }); });
  await page.getByRole('button', { name: '업데이트 확인', exact: true }).click();
  await expect(page.getByText('최신 버전입니다.')).toBeVisible();
});

test('시작 시 업데이트 서버가 응답하지 않아도 앱을 사용할 수 있고 6시간 후 재확인한다', async ({ page }) => {
  await page.clock.install();
  await page.addInitScript(() => { Object.assign(window, { nextUpdate: 'offline' }); });
  await page.goto('/');
  await page.getByRole('button', { name: '설정', exact: true }).click();
  await expect(page.getByText(/새 버전을 확인할 수 없습니다/)).toBeVisible();
  await page.evaluate(() => { Object.assign(window, { nextUpdate: '0.2.12' }); });
  await page.clock.fastForward(6 * 60 * 60 * 1000);
  await expect(page.getByText('새 버전 · v0.2.12')).toBeVisible();
  await expect(page.getByText(/새 버전을 확인할 수 없습니다/)).toHaveCount(0);
});

test('MCP와 프로젝트 없이 질문하고 설정에서 실제 제공된 한도만 표시한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('첫 번째 질문');
  await page.getByRole('button', { name: '보내기', exact: true }).click();
  await expect(page.getByText('codex 답변')).toBeVisible();
  await ask.fill('추가 질문');
  await ask.press('Enter');
  await expect(page.getByText('codex 답변')).toHaveCount(2);
  await ask.fill('독립 질문');
  await page.getByRole('button', { name: '모델 선택' }).click();
  await page.getByRole('button', { name: 'Claude Code', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: '새 대화' }).click();
  await expect(page.getByText('codex 답변')).toHaveCount(0);
  await expect(ask).toHaveValue('독립 질문');
  await page.getByRole('button', { name: '보내기', exact: true }).click();
  await expect(page.getByText('claude 답변')).toBeVisible();
  const requests = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: { prompt: string } }[] }).testRequests);
  const prompts = requests.filter((item) => item.op === 'ai_ask').map((item) => JSON.parse(item.args.prompt));
  expect(prompts[1].history[0].question).toBe('첫 번째 질문');
  expect(prompts[2].history).toEqual([]);
  expect(requests.some((item) => ['ai_limits', 'get_mcp_status', 'search'].includes(item.op))).toBe(false);
  await page.getByRole('button', { name: 'AI 연결' }).click();
  await expect(page.getByText('로그인됨')).toHaveCount(2);
  await expect(page.getByText('미설치', { exact: true })).toBeVisible();
  const check = page.getByRole('button', { name: '남은 한도 확인' });
  await check.first().click();
  await expect(page.getByText('42% 남음')).toBeVisible();
  await expect(page.getByText('0% 남음', { exact: true })).toBeVisible();
  await expect(page.getByRole('progressbar', { name: '주간' })).toHaveAttribute('value', '42');
  await check.last().click();
  await expect(page.getByText('한도 정보를 제공하지 않습니다.')).toBeVisible();
});

const skillFile = {
  title: 'bug-bash.zip · bug-bash/SKILL.md',
  text: "---\nname: 'bug-bash'\ndescription: 전체 점검\ntrigger: 버그 점검\n---\n# Bug Bash\n문제를 재현하세요.",
};

test('스킬 적용 요청은 프로젝트 라이브러리에 저장하기 전에 확인하고 AI에 보내지 않는다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.evaluate(file => { Object.assign(window, { nextFiles: [file] }); }, skillFile);
  await page.getByRole('button', { name: '파일 첨부', exact: true }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('이거 스킬로 적용해줘');
  await ask.press('Enter');
  const dialog = page.getByRole('dialog', { name: '라이브러리에 스킬 추가' });
  await expect(dialog.getByLabel('제목')).toHaveValue('bug-bash');
  await expect(dialog.getByLabel('지침')).toHaveValue(skillFile.text);
  await dialog.getByRole('button', { name: '취소' }).click();
  await expect(ask).toHaveValue('이거 스킬로 적용해줘');
  expect(await page.evaluate(() => sessionStorage.getItem('testSkills'))).toBeNull();
  await ask.press('Enter');
  await dialog.getByRole('button', { name: '스킬로 저장' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(ask).toHaveValue('');
  const calls = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: unknown }[] })
    .testRequests.filter(item => ['ai_ask', 'save_ai_turn', 'save_entry'].includes(item.op)));
  expect(calls).toEqual([{ op: 'save_entry', args: {
    project_id: 'project', title: 'bug-bash', kind: 'skill', status: 'active', body: skillFile.text,
    metadata: { description: '전체 점검', trigger: '버그 점검' }, require_unique_title: true,
  } }]);
  await page.getByRole('button', { name: '스킬', exact: true }).click();
  await expect(page.getByRole('button', { name: /bug-bash/ })).toBeVisible();
});

test('이전 대화의 ZIP에서 스킬만 골라 저장하고 같은 이름의 재등록을 막는다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.evaluate(file => {
    Object.assign(window, { nextFiles: [
      { title: 'tools.zip · scripts/install.sh', text: 'echo hello' },
      { title: 'tools.zip · other/SKILL.md', text: '# Other' }, file,
    ] });
  }, skillFile);
  await page.getByRole('button', { name: '파일 첨부', exact: true }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('이거 스킬로 적용해줘');
  await ask.press('Enter');
  await page.getByRole('button', { name: '채팅으로만 보내기' }).click();
  await expect(page.getByText('codex 답변')).toBeVisible();
  expect(await page.evaluate(() => sessionStorage.getItem('testSkills'))).toBeNull();
  await page.getByRole('button', { name: '새 대화', exact: true }).click();
  await page.locator('.ai-record').filter({ hasText: '이거 스킬로 적용해줘' }).click();
  const add = page.getByRole('button', { name: '라이브러리에 스킬 추가' });
  await add.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.locator('option')).toHaveCount(2);
  await dialog.getByLabel('스킬 파일').selectOption({ label: skillFile.title });
  await expect(dialog.getByLabel('제목')).toHaveValue('bug-bash');
  await dialog.getByRole('button', { name: '스킬로 저장' }).click();
  await expect(dialog).toHaveCount(0);
  await add.click();
  await dialog.getByLabel('스킬 파일').selectOption({ label: skillFile.title });
  await dialog.getByRole('button', { name: '스킬로 저장' }).click();
  await expect(dialog.getByRole('alert')).toContainText('같은 제목');
  const saved = await page.evaluate(() => JSON.parse(sessionStorage.getItem('testSkills')!));
  expect(saved).toMatchObject([{ body: skillFile.text, title: 'bug-bash', status: 'active' }]);
});

test('일반 대화에 첨부한 스킬은 열려 있는 프로젝트에 등록하지 않는다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.getByRole('button', { name: '프로젝트 없이 새 대화' }).click();
  await page.evaluate(file => { Object.assign(window, { nextFiles: [file] }); }, skillFile);
  await page.getByRole('button', { name: '파일 첨부', exact: true }).click();
  await expect(page.getByText(/스킬을 저장하려면 프로젝트를 열고/)).toBeVisible();
  await expect(page.getByRole('button', { name: '라이브러리에 스킬 추가' })).toHaveCount(0);
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('내용만 설명해줘');
  await ask.press('Enter');
  await expect(page.getByText('codex 답변')).toBeVisible();
  await expect(page.getByRole('button', { name: '라이브러리에 스킬 추가' })).toHaveCount(0);
  expect(await page.evaluate(() => sessionStorage.getItem('testSkills'))).toBeNull();
});

test('라이브러리에서 AI 연결 없이 SKILL.md를 불러오고 지침을 수정해 저장한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.evaluate(() => {
    Object.assign(window, { testProviders: [], nextFiles: [{ title: 'SKILL.md', text: '# 점검 안내\n원문' }] });
  });
  await page.getByRole('button', { name: '스킬', exact: true }).click();
  await page.getByRole('button', { name: '파일에서 스킬 가져오기' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByLabel('제목')).toHaveValue('점검 안내');
  await dialog.getByLabel('지침').fill('수정한 지침');
  await dialog.getByRole('button', { name: '스킬로 저장' }).click();
  await expect(page.getByRole('button', { name: /점검 안내/ })).toBeVisible();
  await expect(page.getByText('수정한 지침', { exact: true })).toBeVisible();
});

test('파일 선택은 프로젝트를 변경하지 않고 전송할 때 요청과 첨부를 함께 전달한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  const question = '이 스킬은 배포용이야. 현재 프로젝트 구성에 맞춰 어떤 부분을 바꾸면 될까?';
  await ask.fill(question);
  const files = ['SKILL.md', 'AGENTS.md', 'main.rs', 'setup.ts', '설계.txt', '메모.md', '제외.txt']
    .map((title, i) => ({ title, text: '내용 ' + i }));
  await page.evaluate(nextFiles => { Object.assign(window, { nextFiles }); }, files);
  const calls = () => page.evaluate(() => (window as unknown as {
    testRequests: { op: string; args: Record<string, unknown> }[];
  }).testRequests.filter(item => /^(ai_attach_file|ai_ask|ai_import_file|create_entry|create_document|save_ai_turn)$/.test(item.op)));
  await page.getByRole('button', { name: '파일 첨부', exact: true }).click();
  await expect(page.getByRole('button', { name: '삭제 SKILL.md' })).toBeVisible();
  await expect(page.getByRole('combobox', { name: '파일 첨부 시' })).toHaveCount(0);
  await page.getByRole('button', { name: '삭제 제외.txt' }).click();
  await expect(ask).toHaveValue(question);
  expect(await calls()).toEqual([{ op: 'ai_attach_file', args: {} }]);
  await ask.press('Enter');
  await expect(page.getByText('codex 답변')).toBeVisible();
  await expect(page.locator('.ai-question details')).toHaveCount(6);
  const requests = await calls();
  expect(requests.map(item => item.op)).toEqual(['ai_attach_file', 'ai_ask', 'save_ai_turn']);
  expect(requests[1].args.project_id).toBe('project');
  expect(JSON.parse(String(requests[1].args.prompt))).toEqual({
    history: [], question, excerpts: files.slice(0, -1).map(file => ({ ...file, file: true })),
  });
});

test('ZIP 안의 스크립트와 바이너리를 함께 보내고 바이너리 원본은 대화 기록에서 뺀다', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => {
    Object.assign(window, {
      testProviders: [{ id: 'gemini', state: 'aiReady' }],
      nextFiles: [
        { title: 'example.zip · scripts/test.sh', text: 'echo ok' },
        { title: 'example.zip · image.png', text: '[Image]', image_base64: 'iVBORw0KGgo=' },
        { title: 'example.zip · raw.bin', text: '[Binary, 3 bytes]', binary_base64: 'AP8B' },
        { error: 'example.zip · broken.zip' },
      ],
    });
  });
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.getByRole('button', { name: '파일 첨부' }).click();
  await expect(page.getByText('example.zip · broken.zip')).toBeVisible();
  await expect(page.getByText('example.zip · raw.bin · Base64')).toBeVisible();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('스크립트를 설명해줘');
  await ask.press('Enter');
  await expect(page.getByText('gemini 답변')).toBeVisible();
  const calls = await page.evaluate(() => (window as unknown as {
    testRequests: { op: string; args: Record<string, unknown> }[];
  }).testRequests);
  const args = calls.find(item => item.op === 'ai_ask')!.args;
  expect(args.images).toBeUndefined();
  const excerpts = JSON.parse(String(args.prompt)).excerpts;
  expect(excerpts).toMatchObject([
    { title: 'example.zip · scripts/test.sh', text: 'echo ok' },
    { title: 'example.zip · image.png', base64: 'iVBORw0KGgo=' },
    { title: 'example.zip · raw.bin', base64: 'AP8B' },
  ]);
  const saved = calls.find(item => item.op === 'save_ai_turn')!.args;
  expect(saved.excerpts).toHaveLength(3);
  expect(JSON.stringify(saved)).not.toMatch(/iVBORw0KGgo=|AP8B/);
});

test('프로젝트 컨텍스트와 직접 첨부를 독립적으로 제어하고 일반 대화는 프로젝트를 보내지 않는다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '새 문서', exact: true }).first().click();
  await page.getByRole('textbox', { name: '제목', exact: true }).fill('자료 제목');
  await page.getByRole('textbox', { name: '본문', exact: true }).fill('선택한 본문');
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.getByText('선택한 본문').first()).toBeVisible();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.getByRole('button', { name: '프로젝트에서 첨부' }).click();
  const search = page.getByRole('dialog').getByRole('textbox');
  await search.fill('자료');
  await search.press('Enter');
  await page.getByRole('button', { name: /자료 제목.*선택한 본문/ }).click();
  await page.getByRole('textbox', { name: '질문을 입력하세요' }).fill('요약');
  await page.getByRole('button', { name: '보내기', exact: true }).click();
  await expect(page.getByText('codex 답변')).toBeVisible();
  const toggle = page.getByRole('checkbox', { name: '프로젝트 컨텍스트' });
  await expect(toggle).toBeChecked();
  await expect(page.getByText(/프로젝트 요약과 관련 발췌문.*삭제는 승인 후 실행/)).toBeVisible();
  await toggle.uncheck();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('컨텍스트 끔');
  await ask.press('Enter');
  await expect(page.getByText('codex 답변')).toHaveCount(2);
  await page.getByRole('button', { name: '프로젝트 없이 새 대화' }).click();
  await expect(toggle).toHaveCount(0);
  await expect(page.getByRole('button', { name: '프로젝트에서 첨부' })).toHaveCount(0);
  await ask.fill('일반 질문');
  await ask.press('Enter');
  await expect(page.getByText('codex 답변')).toHaveCount(1);
  const calls = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: { prompt: string; project_id: string | null } }[] }).testRequests
    .filter((item) => item.op === 'ai_ask').map((item) => item.args));
  expect(calls.map((args) => args.project_id)).toEqual(['project', null, null]);
  expect(JSON.parse(calls[0].prompt)).toEqual({ history: [], question: '요약', excerpts: [{ title: '자료 제목', text: '선택한 본문' }] });
});

test('앱 재시작 후 대화를 복구하고 이전 대화 재개와 개별 삭제를 지원한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = async (message: string) => {
    await page.getByRole('textbox', { name: '질문을 입력하세요' }).fill(message);
    await page.getByRole('button', { name: '보내기', exact: true }).click();
    await expect(page.getByRole('textbox', { name: '질문을 입력하세요' })).toHaveValue('');
  };
  await ask('첫 대화');
  await page.getByRole('button', { name: '새 대화' }).click();
  await ask('별도 질문');
  await page.reload();
  await expect(page.getByText('codex 답변')).toBeVisible();
  await page.getByRole('button', { name: /첫 대화 Codex/ }).click();
  await ask('이어서 질문');
  const calls = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: { prompt: string } }[] }).testRequests.filter((item) => item.op === 'ai_ask'));
  expect(calls.length).toBe(1);
  expect(JSON.parse(calls[0].args.prompt).history).toEqual([{ question: '첫 대화', answer: 'codex 답변', excerpts: [] }]);
  await page.evaluate(() => sessionStorage.setItem('noCli', 'yes'));
  await page.reload();
  await expect(page.getByText('codex 답변')).toHaveCount(2);
  await expect(page.getByRole('textbox', { name: '질문을 입력하세요' })).toHaveCount(0);
  await page.getByRole('button', { name: '삭제 첫 대화' }).click();
  await page.getByRole('dialog', { name: '이 대화를 삭제할까요?' }).getByRole('button', { name: '삭제', exact: true }).click();
  await expect(page.getByText('codex 답변')).toHaveCount(0);
  await page.reload();
  await expect(page.getByText('codex 답변')).toHaveCount(1);
  await expect(page.getByRole('button', { name: '삭제 첫 대화' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: '삭제 별도 질문' })).toBeVisible();
});

test('다음 질문은 Tab으로 채우고 사용자가 보낼 때까지 전송하지 않는다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  const suggestion = 'Windows에서 재현하는 방법을 정리해 줘';
  await page.evaluate(text => { Object.assign(window, { reply: '확인했습니다.\n<kl-next>' + text + '</kl-next>' }); }, suggestion);
  await ask.fill('프로젝트 버그 확인');
  await ask.press('Enter');
  const hint = page.locator('.chat-completion');
  await expect(hint).toHaveText(suggestion);
  await expect(page.locator('.ai-log')).not.toContainText('kl-next');
  await expect(ask).toHaveValue('');
  const calls = () => page.evaluate(() => (window as unknown as { testRequests: { op: string; args: { prompt: string; suggest_follow_up: boolean } }[] })
    .testRequests.filter(item => item.op === 'ai_ask').map(item => item.args));
  await ask.fill('Win');
  await expect(hint).toHaveText(suggestion);
  await ask.press('Tab');
  await expect(ask).toBeFocused();
  await expect(ask).toHaveValue(suggestion);
  await expect(hint).toHaveCount(0);
  expect(await calls()).toHaveLength(1);
  expect((await calls())[0].suggest_follow_up).toBe(true);
  await ask.fill('다른 질문');
  await ask.press('Enter');
  await expect(page.getByText('확인했습니다.', { exact: true })).toHaveCount(2);
  const prompt = JSON.parse((await calls())[1].prompt);
  expect(prompt.history[0].answer).toBe('확인했습니다.');
  expect(JSON.stringify(prompt)).not.toContain(suggestion);
  await page.reload();
  await expect(hint).toHaveText(suggestion);
  await page.getByText('확인했습니다.', { exact: true }).last().click();
  await page.keyboard.press('Tab');
  await expect(ask).toHaveValue(suggestion);
  await ask.fill('');
  await ask.press('Escape');
  await expect(hint).toHaveCount(0);
  await ask.press('Tab');
  await expect(ask).not.toBeFocused();
  await expect(ask).toHaveValue('');
});

test('대화 본문에서 타이핑하면 첫 글자부터 입력하고 다른 입력 필드와 단축키는 그대로 둔다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await expect(ask).toBeVisible();
  await page.keyboard.type('Check 1');
  await expect(ask).toHaveValue('Check 1');
  await ask.press('Enter');
  await page.getByText('codex 답변', { exact: true }).click();
  await page.keyboard.type('xyz');
  await expect(ask).toHaveValue('xyz');
  await page.getByRole('button', { name: '모델 선택' }).click();
  const search = page.getByRole('textbox', { name: '모델 검색' });
  await search.pressSequentially('abc');
  await expect(search).toHaveValue('abc');
  await expect(ask).toHaveValue('xyz');
  await search.press('Escape');
  await page.getByText('codex 답변', { exact: true }).click();
  await page.keyboard.press('Control+b');
  await expect(ask).not.toBeFocused();
  await page.keyboard.type('2');
  await expect(ask).toHaveValue('xyz2');
});

test('키보드 포커스는 현재 채팅 탭만 따라가며 대화상자에서 빠져나오지 않는다', async ({ page }) => {
  await page.goto('/');
  const chat = page.getByRole('button', { name: 'AI 채팅' });
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await chat.click();
  await ask.fill('첫 탭');
  await chat.click({ modifiers: ['ControlOrMeta'] });
  await expect(page.getByRole('tab', { name: /AI 채팅/ })).toHaveCount(2);
  await expect(ask).toHaveValue('');
  await page.keyboard.type('second');
  await expect(ask).toHaveValue('second');
  await page.getByRole('tab').first().click();
  await expect(ask).toHaveValue('첫 탭');
  await page.keyboard.type('1');
  await expect(ask).toHaveValue('첫 탭1');
  await page.getByRole('button', { name: '새 대화', exact: true }).click();
  await expect(page.getByRole('dialog')).toBeVisible();
  await page.keyboard.type('ignored');
  await page.keyboard.press('Escape');
  await expect(ask).toHaveValue('첫 탭1');
  await page.getByRole('tab').last().click();
  await expect(ask).toHaveValue('second');
});

test('한글 조합 중에는 추천을 수락하지 않고 선택 영역과 일반 Tab 이동을 유지한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('버그 분석');
  await ask.press('Enter');
  const hint = page.locator('.chat-completion');
  await expect(hint).toContainText('재현 절차');
  await ask.evaluate(input => {
    input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, isComposing: true }));
    input.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }));
  });
  await expect(ask).toHaveValue('');
  await ask.fill('아직');
  await ask.press('ArrowLeft');
  await expect(hint).toHaveCount(0);
  await ask.press('Tab');
  await expect(ask).toHaveValue('아직');
  await ask.fill('');
  await ask.press('Shift+Tab');
  await expect(ask).not.toBeFocused();
  await expect(ask).toHaveValue('');
  await page.getByRole('button', { name: '다음 질문 완성 (Tab)' }).click();
  await expect(ask).toHaveValue(/재현 절차/);
  await expect(ask).toBeFocused();
});

test('붙여넣기 단축키로 스크린샷은 첨부하고 일반 텍스트는 입력한다', async ({ page, context, browserName }) => {
  test.skip(browserName !== 'chromium', 'Clipboard permissions require Chromium');
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await expect(ask).toBeVisible();
  await page.evaluate(async () => {
    const canvas = document.createElement('canvas');
    const png = await new Promise<Blob>(resolve => canvas.toBlob(blob => resolve(blob!)));
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': png })]);
  });
  await page.keyboard.press('ControlOrMeta+v');
  await expect(ask).toBeFocused();
  await expect(page.locator('.ai-attachments img')).toHaveJSProperty('naturalWidth', 300);
  await expect(ask).toHaveValue('');
  await page.evaluate(() => navigator.clipboard.writeText('확인해 줘'));
  await page.keyboard.press('ControlOrMeta+v');
  await expect(ask).toHaveValue('확인해 줘');
  await expect(page.locator('.ai-attachments .chip')).toHaveCount(1);
});

test('채팅에 이미지와 여러 파일을 붙여넣고 확인한 항목만 전송한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('내용 정리');
  const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
  const prevented = await ask.evaluate((input, data) => {
    const paste = (...files: File[]) => {
      const clipboardData = new DataTransfer();
      clipboardData.setData('text/plain', 'file:///private/secret');
      files.forEach(file => clipboardData.items.add(file));
      return !input.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
    };
    return [
      paste(),
      paste(new File([Uint8Array.from(atob(data), c => c.charCodeAt(0))], 'image.png', { type: 'image/png' })),
      paste(new File(['오류'], 'broken.zip'), new File(['본문'], '한글 파일.txt'), new File(['삭제할 내용'], 'skip.md')),
    ];
  }, png);
  expect(prevented).toEqual([false, true, true]);
  await expect(page.getByText('broken.zip · 압축 파일 오류')).toBeVisible();
  const image = page.getByRole('button', { name: '삭제 image.png' }).locator('img');
  await expect(image).toHaveJSProperty('naturalWidth', 1);
  await expect(page.getByRole('button', { name: '삭제 한글 파일.txt' })).toBeVisible();
  await expect(ask).toHaveValue('내용 정리');
  const calls = () => page.evaluate(() => (window as unknown as {
    testRequests: { op: string; args: Record<string, unknown> }[];
  }).testRequests.filter(item => /^ai_(attach_file|paste_file|ask)$|^save_ai_turn$/.test(item.op)));
  expect((await calls()).map(item => item.op)).toEqual(Array(4).fill('ai_paste_file'));
  await page.getByRole('button', { name: '삭제 skip.md' }).click();
  await ask.press('Enter');
  await expect(page.getByText('codex 답변')).toBeVisible();
  const requests = await calls();
  const sent = requests.find(item => item.op === 'ai_ask')!.args;
  expect(sent.images).toEqual([png]);
  const excerpts = [{ title: 'image.png', text: '[Image]', file: true }, { title: '한글 파일.txt', text: '본문', file: true }];
  expect(JSON.parse(String(sent.prompt))).toMatchObject({ question: '내용 정리', excerpts });
  expect(requests.find(item => item.op === 'save_ai_turn')?.args.excerpts).toEqual(excerpts);
  await expect(image).toHaveCount(0);
});

test('Enter 전송, 한글 조합, 모델과 추론 선택, 파일 첨부를 지원한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('한글 질문');
  await ask.press('Shift+Enter');
  await expect(ask).toHaveValue('한글 질문\n');
  await ask.press('End');
  await ask.pressSequentially('second line');
  await ask.evaluate((input) => {
    input.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, isComposing: true }));
    input.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    input.dispatchEvent(new KeyboardEvent('keyup', { key: 'Enter', bubbles: true }));
  });
  await expect(page.getByText('codex 답변')).toHaveCount(0);
  await page.getByRole('button', { name: '모델 선택' }).click();
  await page.getByRole('textbox', { name: '모델 검색' }).fill('test');
  await page.getByRole('button', { name: 'Test Model' }).click();
  await page.getByRole('button', { name: '매우 높음' }).click();
  await expect(ask).toHaveValue('한글 질문\nsecond line');

  await page.evaluate(() => Object.assign(window, { nextAttachment: { title: 'example.txt', text: 'file text', file: true } }));
  await page.getByRole('button', { name: '파일 첨부' }).click();
  await expect(page.getByRole('button', { name: '삭제 example.txt' })).toBeVisible();
  await page.evaluate(() => Object.assign(window, {
    pauseAi: true, nextAttachment: { title: 'example.png', text: '', file: true, image_base64: 'aGVsbG8=' },
  }));
  await page.getByRole('button', { name: '파일 첨부' }).click();
  await expect(page.getByRole('button', { name: '삭제 example.png' })).toBeVisible();
  await ask.press('Enter');
  await expect(page.locator('.ai-question')).toContainText('한글 질문');
  await expect(page.getByRole('status')).toContainText('답변을 기다리는 중');
  await expect(page.getByRole('heading', { name: 'AI 채팅' })).toHaveCount(0);
  await expect(page.locator('.ai-question').getByText('나', { exact: true })).toHaveCount(0);
  await ask.press('Enter');
  await page.evaluate(() => (window as unknown as { releaseAi: () => void }).releaseAi());
  await expect(page.getByText('codex 답변')).toBeVisible();
  const requests = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: Record<string, unknown> }[] }).testRequests);
  const calls = requests.filter((item) => item.op === 'ai_ask');
  expect(calls).toHaveLength(1);
  expect(calls[0].args).toMatchObject({ model: 'test-model', effort: 'xhigh', images: ['aGVsbG8='], project_id: null });
  const excerpts = [{ title: 'example.txt', text: 'file text', file: true }, { title: 'example.png', text: '', file: true }];
  expect(JSON.parse(String(calls[0].args.prompt)).excerpts).toEqual(excerpts);
  expect(requests.find((item) => item.op === 'save_ai_turn')?.args.excerpts).toEqual(excerpts);
});

test('좁은 화면에서 대화 목록을 열고 닫을 수 있다', async ({ page }) => {
  await page.setViewportSize({ width: 690, height: 820 });
  await page.goto('/');
  await page.getByRole('button', { name: '메뉴 전환' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const sidebar = page.getByRole('complementary', { name: '대화 기록' });
  const toggle = page.getByRole('button', { name: '대화 기록' });
  await expect(sidebar).toBeHidden();
  await toggle.click();
  await expect(sidebar).toBeVisible();
  await toggle.click();
  await expect(sidebar).toBeHidden();
});

test('대화 저장 실패 시 AI에 다시 묻지 않고 저장만 재시도한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.evaluate(() => { (window as unknown as Record<string, unknown>).failSave = true; });
  await page.getByRole('textbox', { name: '질문을 입력하세요' }).fill('저장 재시도');
  await page.getByRole('button', { name: '보내기', exact: true }).click();
  await expect(page.getByText('codex 답변')).toBeVisible();
  await page.getByRole('alert').getByRole('button').click();
  await expect(page.getByRole('alert')).toHaveCount(0);
  const calls = await page.evaluate(() => (window as unknown as { testRequests: { op: string }[] }).testRequests.map((item) => item.op));
  expect(calls.filter((op) => op === 'ai_ask')).toHaveLength(1);
  expect(calls.filter((op) => op === 'save_ai_turn')).toHaveLength(2);
  await page.reload();
  await expect(page.getByText('codex 답변')).toBeVisible();
});


test('대시보드에서 사용 통계와 추가 저장소를 확인하고 Markdown ZIP을 내보낸다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '대시보드', exact: true }).click();
  await page.getByText('사용 통계', { exact: true }).click();
  await expect(page.getByText(/전체 할 일 완료율 25%/)).toBeVisible();
  await page.getByRole('button', { name: '문서 열람 9' }).click();
  await expect(page.getByRole('img', { name: '문서 열람' })).toBeVisible();
  await page.getByText('저장소 및 프로젝트 연결').click();
  await page.getByLabel('Git remote').fill('github.com/org/repo');
  await page.getByRole('button', { name: '추가', exact: true }).click();
  await expect(page.getByText('github.com/org/repo', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: '해제', exact: true }).click();
  await expect(page.getByText('github.com/org/repo', { exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'Markdown ZIP' }).click();
  await expect(page.getByText('knowledge.zip')).toBeVisible();
});

test('입력창에서 시간대별·주간 사용량을 한 번에 확인한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const toggle = page.getByRole('button', { name: '플랜 사용량 한도' });
  await toggle.click();
  const popup = page.getByRole('dialog', { name: '플랜 사용량 한도' });
  await expect(popup.getByRole('progressbar', { name: '5시간 제한 사용량' })).toHaveAttribute('value', '100');
  await expect(popup.getByRole('progressbar', { name: '주간 사용량' })).toHaveAttribute('value', '58');
  await expect(popup.getByText(/초기화/)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(popup).toBeHidden();
  await toggle.click();
  await popup.getByRole('button', { name: '모두 보기' }).click();
  await expect(page.getByRole('heading', { name: 'AI 연결' })).toBeVisible();
});

test('AI 연결에서 Claude 로그인을 취소하거나 완료하고 자동으로 상태를 갱신한다', async ({ page }) => {
  await page.addInitScript(() => { Object.assign(window, { claudeSignedOut: true }); });
  await page.goto('/');
  await page.getByRole('button', { name: '설정', exact: true }).click();
  const row = page.locator('.ai-provider').filter({ hasText: 'Claude Code' });
  const signIn = row.getByRole('button', { name: '로그인', exact: true });
  await signIn.click();
  await expect(row.getByRole('status')).toContainText('자동으로 연결');
  await row.getByRole('button', { name: '취소', exact: true }).click();
  await expect(signIn).toBeEnabled();
  await signIn.click();
  await expect(row.getByRole('status')).toBeVisible();
  await page.evaluate(() => (window as unknown as { finishLogin: () => void }).finishLogin());
  await expect(row.getByText('로그인됨')).toBeVisible();
  await expect(row.getByRole('button', { name: '남은 한도 확인' })).toBeEnabled();
  await expect(signIn).toHaveCount(0);
});

test('새 작업에 관련 프로젝트를 선택하고 상위 자료와 나누어 읽는다', async ({ page }) => {
  await page.addInitScript(() => {
    const local = window as unknown as { __TAURI_INTERNALS__: { invoke: (command: string, input: { op: string; args: Record<string, unknown> }) => Promise<unknown> } };
    const original = local.__TAURI_INTERNALS__.invoke;
    let saved: unknown;
    local.__TAURI_INTERNALS__.invoke = async (command, input) => {
      const { op, args } = input;
      if (op === 'list_projects') {
        const projects = await original(command, input) as unknown[];
        return projects.length ? [...projects, { id: 'other', name: '참조 모듈' }, { id: 'parent', name: '공통' }] : [];
      }
      if (op === 'list_project_upstreams') return [{ id: 'parent', name: '공통' }];
      if (op === 'list_entries') return args.kind === 'task' && saved ? [saved] : [];
      if (op === 'start_task') {
        if (JSON.stringify(args.related_project_ids) !== '["other"]') throw new Error('관련 프로젝트 선택을 확인하세요');
        saved = { ...args, id: 'started', kind: 'task', status: 'in_progress', revision: 1, updated_at: new Date().toISOString(),
          context: {
            upstream_sources: [{ project_name: '공통', title: '승인 정책', id: 'a', revision: 1, excerpt: '담당자 확인' }],
            related_sources: [{ project_name: '참조 모듈', title: '사례', id: 'b', revision: 2, excerpt: '결제 사례' }],
          } };
        return saved;
      }
      if (op === 'get_task_run') return saved;
      return original(command, input);
    };
  });
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '작업 이력', exact: true }).click();
  await page.getByRole('button', { name: '작업 시작', exact: true }).first().click();
  await page.getByRole('textbox', { name: '제목', exact: true }).fill('공통 자료 확인');
  await page.getByText('함께 참고할 프로젝트', { exact: false }).click();
  await expect(page.getByRole('checkbox', { name: '공통' })).toHaveCount(0);
  await page.getByRole('checkbox', { name: '참조 모듈' }).check();
  await page.locator('.entry-editor').getByRole('button', { name: '작업 시작' }).click();
  await page.getByText('상위 프로젝트 기준 자료', { exact: false }).click();
  await expect(page.getByText('담당자 확인', { exact: true })).toBeVisible();
  await page.getByText('관련 프로젝트 자료', { exact: false }).click();
  await expect(page.getByText('결제 사례', { exact: true })).toBeVisible();
});

test('완료 보기에서 폐기 유형과 사유로 항목을 찾는다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '할 일', exact: true }).first().click();
  await expect(page.getByRole('button', { name: /진행 항목/ })).toBeVisible();
  await expect(page.getByRole('button', { name: /폐기 항목/ })).toHaveCount(0);
  await page.getByRole('button', { name: '완료', exact: true }).click();
  await expect(page.getByRole('button', { name: /완료 항목/ })).toBeVisible();
  await page.locator('.workflow-board-controls').getByLabel('종료 유형').selectOption('dropped');
  await expect(page.getByRole('button', { name: /완료 항목/ })).toHaveCount(0);
  await expect(page.getByRole('button', { name: /폐기 항목.*범위 제외/ })).toBeVisible();
  await page.getByRole('button', { name: /폐기 항목.*범위 제외/ }).click();
  await expect(page.getByRole('heading', { name: '폐기 항목', exact: true })).toBeVisible();
});

test('이슈 유형을 바꾸면 선택도 바뀌고 발행한 질의의 답변 이력을 확인할 수 있다', async ({ page }) => {
  await page.addInitScript(() => {
    const local = window as unknown as { __TAURI_INTERNALS__: { invoke: (command: string, input: { op: string }) => Promise<unknown> } };
    const original = local.__TAURI_INTERNALS__.invoke;
    const updated = '2026-01-01T00:00:00Z';
    const common = { project_id: 'project', kind: 'issue', body: '내용', revision: 2, updated_at: updated };
    local.__TAURI_INTERNALS__.invoke = async (command, input) => {
      if (['list_attachments', 'list_work_areas'].includes(input.op)) return [];
      if (input.op === 'list_issues') return [
        { ...common, id: 'bug', title: '결제 오류', status: 'open', metadata: { issue_kind: 'issue' } },
        { ...common, id: 'qa', title: '결제 취소 방법', status: 'resolved', metadata: {
          issue_kind: 'question', knowledge_document_id: 'doc',
          answer: { id: 'answer', body: '수정한 답변', kind: 'answer', created_at: updated, history: [{ body: '처음 답변', replaced_at: updated }] },
        } },
      ];
      return original(command, input);
    };
  });
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '이슈', exact: true }).first().click();
  await page.getByRole('button', { name: /결제 오류/ }).click();
  await page.locator('.list-head').getByLabel('유형').selectOption('question');
  await expect(page.getByRole('heading', { name: '결제 취소 방법' })).toBeVisible();
  await expect(page.getByRole('button', { name: '연결된 지식 문서' })).toBeVisible();
  await expect(page.getByRole('button', { name: '질의응답 문서로 저장' })).toHaveCount(0);
  await page.getByText('수정 이력', { exact: true }).click();
  await expect(page.getByText('처음 답변', { exact: true })).toBeVisible();
});

test('시간 초과 시 마지막 조각까지 저장하고 다시 열어 이어 쓴다', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => { Object.assign(window, { streamAi: true, failSave: true }); });
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('긴 답변');
  await ask.press('Enter');
  await expect(page.locator('.ai-stream')).toHaveText('긴 답변 출력 중');
  await page.evaluate(() => (window as unknown as { timeoutStream: (q: string) => void }).timeoutStream('긴 답변'));
  await expect(page.getByRole('alert')).toContainText('저장하지 못했습니다');
  await page.getByRole('alert').getByRole('button').click();
  await expect(page.getByText(/여기까지 저장했습니다/)).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { testRequests: { op: string }[] }).testRequests
    .filter(item => item.op === 'ai_ask').length)).toBe(1);
  await page.reload();
  await expect(page.getByText('긴 답변 출력 중 마지막 줄', { exact: true })).toHaveCount(1);
  await expect(page.getByText(/여기까지 저장했습니다/)).toBeVisible();
  await ask.press('Tab');
  await expect(ask).toHaveValue(/이어서 작성/);
  await ask.press('Enter');
  await expect(page.getByText('codex 답변')).toBeVisible();
  const last = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: { prompt: string } }[] })
    .testRequests.find(item => item.op === 'ai_ask')!.args.prompt);
  expect(JSON.parse(last).history).toEqual([{ question: '긴 답변', excerpts: [], answer: '긴 답변 출력 중 마지막 줄', interruption: 'timeout' }]);
});

test('응답 중단 시 대기 질문은 직접 재개할 때까지 남겨 둔다', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => { Object.assign(window, { streamAi: true }); });
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  for (const question of ['문서 작성', '검토']) {
    await ask.fill(question);
    await ask.press('Enter');
  }
  await page.evaluate(() => (window as unknown as { timeoutStream: (q: string) => void }).timeoutStream('문서 작성'));
  await expect(page.locator('.ai-queue')).toContainText('검토');
  await expect(page.locator('.ai-stream')).toHaveCount(0);
  const saved = await page.evaluate(() => JSON.parse(sessionStorage.getItem('testChats')!));
  expect(saved[0].turns[0].activities.at(-1).status).toBe('stopped');
  await page.getByRole('button', { name: '대기 질문 계속 전송' }).click();
  await expect(page.locator('.ai-stream')).toHaveText('검토 출력 중');
  await expect(page.getByText('문서 작성 출력 중 마지막 줄', { exact: true })).toHaveCount(1);
});

test('스트리밍 중 다른 대화와 설정으로 이동하고 취소는 현재 대화에만 적용한다', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => { Object.assign(window, { streamAi: true }); });
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('첫 요청');
  await ask.press('Enter');
  await expect(page.locator('.ai-stream')).toHaveText('첫 요청 출력 중');
  await expect(ask).toBeEditable();
  await expect(page.getByRole('button', { name: '파일 첨부' })).toBeEnabled();
  await page.getByRole('button', { name: '모델 선택' }).click();
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: '새 대화', exact: true }).click();
  await ask.fill('두 번째');
  await ask.press('Enter');
  await expect(page.locator('.ai-stream')).toHaveText('두 번째 출력 중');
  await page.getByRole('button', { name: '취소', exact: true }).click();
  await expect(page.getByRole('alert')).toContainText('요청을 취소');
  await page.locator('.ai-record').filter({ hasText: '첫 요청' }).click();
  await expect(page.locator('.ai-stream')).toHaveText('첫 요청 출력 중');
  await page.getByRole('button', { name: 'AI 연결' }).click();
  await expect(page.getByRole('heading', { name: 'AI 연결' })).toBeVisible();
  expect(await page.evaluate(() => sessionStorage.getItem('testChats'))).toBeNull();
  await page.evaluate(() => (window as unknown as { finishStream: (q: string) => void }).finishStream('첫 요청'));
  await expect.poll(() => page.evaluate(() => sessionStorage.getItem('testChats'))).toContain('첫 요청 최종 답변');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.locator('.ai-record').filter({ hasText: '첫 요청' }).click();
  await expect(page.getByText('첫 요청 최종 답변')).toHaveCount(1);
  const saved = await page.evaluate(() => JSON.parse(sessionStorage.getItem('testChats')!));
  expect(saved).toHaveLength(1);
  expect(saved[0].turns).toHaveLength(1);
});

test('같은 대화의 후속 질문은 앞 답변을 포함해 순서대로 실행하고 작성 중인 글을 유지한다', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => { Object.assign(window, { streamAi: true }); });
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  for (const question of ['먼저', '제거할 질문', '다음']) {
    await ask.fill(question);
    await ask.press('Enter');
  }
  await page.getByRole('button', { name: '삭제 제거할 질문' }).click();
  await expect(page.locator('.ai-queue')).toContainText('다음');
  await ask.fill('작성 중');
  const prompts = () => page.evaluate(() => (window as unknown as { testRequests: { op: string; args: { prompt: string } }[] })
    .testRequests.filter(item => item.op === 'ai_ask').map(item => JSON.parse(item.args.prompt)));
  expect(await prompts()).toHaveLength(1);
  await page.evaluate(() => (window as unknown as { finishStream: (q: string) => void }).finishStream('먼저'));
  await expect(page.locator('.ai-stream')).toHaveText('다음 출력 중');
  expect((await prompts())[1].history[0].answer).toBe('먼저 최종 답변');
  await page.evaluate(() => (window as unknown as { finishStream: (q: string) => void }).finishStream('다음'));
  await expect(page.getByText('다음 최종 답변')).toBeVisible();
  await expect(ask).toHaveValue('작성 중');
  expect(await prompts()).toHaveLength(2);
});

test('통합 검색에서 선택한 문답만 미리 보고 상세로 해당 문답에 이동한다', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => sessionStorage.setItem('testChats', JSON.stringify([
    { id: 'new', project_id: 'project', provider: 'codex', title: '최근 대화', updated_at: '2026-06-30', turns: [] },
    { id: 'old', project_id: 'project', provider: 'claude', title: '예전 대화', updated_at: '2026-06-29', turns: [
      { question: '첫 질문', answer: '먼저', excerpts: [] },
      { question: '두 번째 질문', answer: '배포 지침을 작성합니다.', excerpts: [] },
      ...Array.from({ length: 12 }, () => ({ question: '후속 질문', answer: '후속 답변', excerpts: [] })),
    ] },
    { id: 'general', project_id: null, provider: 'codex', title: '일반 기록', updated_at: '2026-06-29',
      turns: [{ question: '배포 질문', answer: '답변', excerpts: [] }] },
  ])));
  await page.reload();
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '새 문서', exact: true }).first().click();
  await page.getByRole('textbox', { name: '제목', exact: true }).fill('배포 메모');
  await page.getByRole('textbox', { name: '본문', exact: true }).fill('문서 내용');
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.getByRole('heading', { name: '배포 메모' })).toBeVisible();
  await page.getByRole('button', { name: '통합 검색', exact: true }).first().click();
  const input = page.getByRole('textbox', { name: '문서, 코드, 대화 기록에서 검색…' });
  await input.fill('배포');
  await input.press('Enter');
  await expect(page.locator('.chat-results mark')).toHaveCount(2);
  const preview = page.locator('.search-result-grid .result-detail');
  await expect(preview).toContainText('문서 내용');
  await page.locator('.chat-results').getByRole('button', { name: /일반 기록/ }).click();
  await expect(preview).toContainText('배포 질문');
  await expect(preview).not.toContainText('문서 내용');
  await expect(input).toHaveValue('배포');
  await page.locator('.search-results').getByRole('button', { name: /배포 메모/ }).click();
  await expect(preview).toContainText('문서 내용');
  await page.locator('.chat-results').getByRole('button', { name: /일반 기록/ }).click();
  await page.getByText('검색 범위 및 옵션').click();
  await page.getByRole('checkbox', { name: '일반 대화 포함' }).uncheck();
  await expect(page.locator('.chat-results mark')).toHaveCount(1);
  await expect(preview).toContainText('문서 내용');
  await page.getByRole('button', { name: '대화 기록', exact: true }).click();
  await page.locator('.chat-results').getByRole('button', { name: /예전 대화/ }).click();
  await expect(page.locator('.chat-results [aria-current=true]')).toContainText('예전 대화');
  await expect(preview).toContainText('두 번째 질문');
  await expect(preview).toContainText('배포 지침을 작성합니다.');
  await expect(preview).not.toContainText(/첫 질문|후속 질문|배포 질문/);
  await preview.getByRole('button', { name: '상세', exact: true }).click();
  await expect(page.locator('.ai-turn[data-match]')).toContainText('두 번째 질문');
  await expect(page.locator('.ai-turn[data-match]')).toBeInViewport();
  await expect(page.locator('.ai-record[aria-current=true]')).toContainText('예전 대화');
});

test('프로젝트가 없어도 일반 대화의 질문을 통합 검색으로 열 수 있다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('프로젝트 없는 대화');
  await ask.press('Enter');
  await expect(page.getByText('codex 답변')).toBeVisible();
  await page.getByRole('button', { name: '통합 검색', exact: true }).first().click();
  const input = page.getByRole('textbox', { name: '대화 기록에서 검색…' });
  await input.fill('없는 대화');
  await input.press('Enter');
  await page.setViewportSize({ width: 540, height: 800 });
  await page.locator('.chat-results button').click();
  const preview = page.locator('.search-result-grid .result-detail');
  await expect(preview).toContainText('codex 답변');
  await expect(page.locator('.chat-results')).toBeHidden();
  await preview.getByRole('button', { name: /목록으로/ }).click();
  await page.locator('.chat-results button').click();
  await preview.getByRole('button', { name: '상세', exact: true }).click();
  await expect(page.locator('.ai-turn[data-match]')).toContainText('프로젝트 없는 대화');
});

test('한 대화에서 일치한 문답이 100개를 넘어도 이어서 표시한다', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => sessionStorage.setItem('testChats', JSON.stringify([{
    id: 'long', project_id: null, provider: 'codex', title: '긴 기록', updated_at: '2026-06-29',
    turns: Array.from({ length: 101 }, (_, i) => ({ question: '검색 대상 ' + i, answer: '답변', excerpts: [] })),
  }])));
  await page.reload();
  await page.getByRole('button', { name: '통합 검색', exact: true }).first().click();
  const search = page.getByRole('textbox', { name: '대화 기록에서 검색…' });
  await search.fill('검색 대상');
  await search.press('Enter');
  await expect(page.locator('.chat-results .search-row')).toHaveCount(100);
  await page.getByRole('button', { name: '더 보기', exact: true }).click();
  await expect(page.locator('.chat-results .search-row')).toHaveCount(101);
  const question = page.locator('.result-detail .ai-question');
  await page.locator('.chat-results .search-row').last().click();
  await expect(question).toHaveText('검색 대상 100');
  await page.locator('.chat-results .search-row').first().click();
  await expect(question).toHaveText('검색 대상 0');
});

test('내부 도구 진행 상태와 스킬 선택 근거를 표시하고 다음 프롬프트에서 제외한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.evaluate(() => { Object.assign(window, { streamAi: true }); });
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('배포 절차');
  await ask.press('Enter');
  const steps = page.locator('.ai-activity');
  await expect(steps.locator('summary')).toContainText('문서·코드 추가 검색 중');
  await steps.locator('summary').click();
  await expect(steps).toContainText('한국어로 답변');
  await expect(steps).toContainText('배포 점검');
  await expect(steps).toContainText('주제 일치');
  await expect(steps).toContainText('체크리스트를 작성하세요.');
  await page.evaluate(() => (window as unknown as { finishStream: (q: string) => void }).finishStream('배포 절차'));
  await expect(steps.locator('summary')).toContainText('작업 3개');
  await page.getByRole('button', { name: 'AI 연결' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await expect(steps.locator('summary')).toContainText('배포 점검');
  await page.getByRole('checkbox', { name: '프로젝트 컨텍스트' }).uncheck();
  await ask.fill('이어서');
  await ask.press('Enter');
  await expect(page.locator('.ai-stream')).toHaveText('이어서 출력 중');
  await expect(steps).toHaveCount(1);
  const last = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: AiTurn & { prompt: string } }[] })
    .testRequests.filter(item => item.op === 'ai_ask').at(-1)!.args);
  expect(last.prompt).not.toContain('체크리스트');
  expect(last.prompt).not.toContain('activities');
});

test('AI가 요청한 삭제는 실제 제목을 보여 주고 승인 여부를 전달한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.evaluate(() => { Object.assign(window, { streamAi: true, confirmDelete: true }); });
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('우유 할 일 삭제');
  await ask.press('Enter');
  const approval = page.getByRole('group', { name: '삭제 승인' });
  await expect(approval).toContainText('할 일 삭제 · 우유 사기');
  await approval.getByRole('button', { name: '삭제', exact: true }).click();
  await expect(approval.getByRole('button', { name: '유지' })).toBeDisabled();
  const calls = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: Record<string, unknown> }[] }).testRequests);
  const request = calls.find(item => item.op === 'ai_ask')!.args.request;
  expect(calls.filter(item => item.op === 'ai_confirm').map(item => item.args)).toEqual([{ request, index: 2, approve: true }]);
  await page.evaluate(() => (window as unknown as { finishStream: (q: string) => void }).finishStream('우유 할 일 삭제'));
  await expect(approval).toHaveCount(0);
});

test('채팅별 할 일에서 연결한 문답으로 이동하고 편집과 연결 해제를 유지한다', async ({ page }) => {
  await page.goto('/');
  await page.evaluate(() => sessionStorage.setItem('testChats', JSON.stringify([
    { id: 'general', project_id: null, provider: 'codex', title: '일반 기록', updated_at: '2026-06-30', turns: [] },
    { id: 'old', project_id: 'project', provider: 'claude', title: '배포 계획', updated_at: '2026-06-29', turns: [
      { question: '첫 질문', answer: '먼저', excerpts: [] },
      { question: '배포 단계 정리', answer: '단계를 정리했습니다.', excerpts: [] },
    ] },
  ])));
  await page.reload();
  await page.getByRole('button', { name: '폴더 선택' }).click();
  const showTodos = () => page.getByRole('button', { name: '할 일', exact: true }).first().click();
  await showTodos();
  const row = page.locator('.todo-row').filter({ hasText: '진행 항목' });
  await row.click();
  const picker = page.getByLabel('기존 채팅 연결');
  await expect(picker.locator('option')).toHaveCount(2);
  await picker.selectOption('old');
  await expect(page.locator('.todo-chat-links')).toContainText('배포 계획');
  await page.locator('.entry-editor .mobile-back').click();
  await page.getByRole('button', { name: '채팅별' }).click();
  await expect(page.locator('.todo-group-head').filter({ hasText: '배포 계획' })).toBeVisible();
  await row.click();
  await expect(page.locator('.ai-turn[data-match]')).toContainText('배포 단계 정리');
  await expect(page.locator('.ai-turn[data-match]')).toBeInViewport();
  await showTodos();
  await row.click();
  await expect(page.locator('.ai-turn[data-match]')).toContainText('배포 단계 정리');
  await showTodos();
  await page.locator('.todo-edit').click();
  await page.getByRole('button', { name: /채팅 연결 해제/ }).click();
  await expect(picker).toBeVisible();
  await page.locator('.entry-editor .mobile-back').click();
  await row.click();
  await expect(page.locator('.entry-editor h1')).toHaveText('진행 항목');
});

test('터미널 명령과 시작 폴더를 확인하고 이 대화의 계속 허용을 해제한다', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: 'AI 채팅' }).click();
  await page.evaluate(() => { Object.assign(window, { streamAi: true, confirmTerminal: true }); });
  const ask = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await ask.fill('노트 확인');
  await ask.press('Enter');
  const approval = page.getByRole('group', { name: '터미널 실행 승인' });
  await expect(approval).toContainText('/project/sample');
  await expect(approval.locator('pre')).toHaveText('cat notes.txt | head -n 5');
  await expect(approval.getByRole('button', { name: '한 번 실행' })).toBeEnabled();
  await approval.getByRole('button', { name: '이 대화에서 계속 허용' }).click();
  await page.evaluate(() => (window as unknown as { finishStream: (q: string) => void }).finishStream('노트 확인'));
  await expect(approval).toHaveCount(0);
  const revoke = page.getByRole('button', { name: '허용 해제', exact: true });
  await revoke.click();
  await expect(revoke).toHaveCount(0);
  const calls = await page.evaluate(() => (window as unknown as { testRequests: { op: string; args: Record<string, unknown> }[] }).testRequests);
  const { request, chat_id } = calls.find(item => item.op === 'ai_ask')!.args;
  expect(chat_id).toBeTruthy();
  expect(calls.find(item => item.op === 'ai_confirm')?.args).toEqual({ request, index: 2, approve: true, allow_chat: true });
  expect(calls.find(item => item.op === 'ai_terminal_access' && item.args.revoke)?.args).toEqual({ project_id: 'project', chat_id, revoke: true });
});
