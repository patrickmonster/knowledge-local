import { expect, test } from '@playwright/test';
import type { Entry, KnowledgeDocument, QualityReport, Settings } from '../../src/api';

test.beforeEach(async ({ page }) => {
  // 운영 IPC와 같은 호출 형태로 사용자 흐름을 검증한다.
  await page.addInitScript(() => {
    const project = { id: 'project', name: '한글 프로젝트', path: 'C:\\작업 폴더\\지식' };
    let projects: typeof project[] = [];
    let documents: (KnowledgeDocument & { deleted?: boolean })[] = [];
    let settings: Settings = {};
    let history: KnowledgeDocument[] = [];
    const graphNode = { id: 'symbol-main', kind: 'function', label: 'greet', path: 'src/main.rs', line: 8 };
    const graphFile = { id: 'file-main', kind: 'file', label: 'main.rs', path: 'src/main.rs' };
    const updated = '2026-01-01T00:00:00Z';
    const decision: Entry = { id: 'decision', project_id: project.id, kind: 'decision', title: 'SQLite 적용', body: 'SQLite로 저장합니다.', status: 'active', updated_at: updated };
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
    const requests: { op: string; args: Record<string, unknown> }[] = [];
    const local = window as unknown as Record<string, unknown>;
    local.testRequests = requests;
    local.__TAURI_INTERNALS__ = {
      async invoke(command: string, input: { op: string; args: Record<string, unknown> }) {
        if (command !== 'dispatch') throw new Error(`잘못된 IPC 명령 ${command}`);
        const { op, args } = input;
        requests.push({ op, args });
        switch (op) {
          case 'list_projects': return projects;
          case 'choose_project': projects = [project]; return project;
          case 'get_project': return { ...project, document_count: documents.length };
          case 'get_index_status': return null;
          case 'import_graphify': return { state: 'ready', nodes: 2, edges: 1 };
          case 'get_graph': return { nodes: [graphNode, graphFile], edges: [{ source: graphFile.id, target: graphNode.id, kind: 'contains' }] };
          case 'analyze_impact': return { impacted: [graphFile] };
          case 'get_file_context': return { path: graphNode.path, nodes: [graphNode], chunks: [{ id: 'code', title: 'greet', body: 'fn greet() {}', line: 8 }] };
          case 'get_mcp_status': return { enabled: true, token: 'fixture-token', bridge: 'knowledge-mcp.exe', url: 'http://127.0.0.1:8765/mcp', read_only: true };
          case 'get_settings': return settings;
          case 'save_settings': settings = { ...settings, ...args }; return settings;
          case 'get_embedding_status': return { ready: false, message: '모델 준비 필요', model_dir: 'C:\\모델' };
          case 'get_autostart': return false;
          case 'get_search_stats': return { searches: 0, failed: 0, helpful: 0, avg_ms: 0, p95_ms: 0 };
          case 'quality_report': {
            if (args.project_id !== project.id) throw new Error('요청에 프로젝트 ID가 필요합니다.');
            return quality;
          }
          case 'list_entries': return [];
          case 'get_entry': if (args.id === decision.id && args.project_id === project.id) return decision; break;
          case 'list_backups': return [];
          case 'list_documents': return documents.filter((doc) => Boolean(doc.deleted) === Boolean(args.trash));
          case 'list_tags': return [];
          case 'get_document': return documents.find((doc) => doc.id === args.id);
          case 'get_document_links': return { links: [], backlinks: [], unresolved: [] };
          case 'document_history': return history;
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
  await page.getByRole('textbox', { name: '문서와 코드에서 검색…' }).fill('지식');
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
