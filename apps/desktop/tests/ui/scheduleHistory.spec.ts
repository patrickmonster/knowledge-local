import { expect, test, type Locator } from '@playwright/test';
import type { CustomMenu } from '../../src/menus';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('knowledge.route', 'documents');
    const fields = ['작업명', '시작일', '종료일', '상태', '브랜치'].map((name, i) => ({ name, type: i === 1 || i === 2 ? 'date' as const : 'text' as const }));
    let menu: CustomMenu = JSON.parse(sessionStorage.getItem('menu') ?? 'null') ??
      { id: 'timeline', name: '개발 일정', icon: 'flag', fields, layout: 'table', template: '' };
    let doc = { id: 'row', title: '서버', body: '---\n작업명: 서버\n시작일: 2026-12-29\n종료일: 2027-01-02\n상태: 완료\n브랜치: main\n---\n\n본문',
      kind: 'menu:timeline', status: 'active', tags: ['A'], updated_at: '2026-12-31', revision: 1 };
    const chats = [
      { id: 'project', project_id: 'local', title: '개발 계획', updated_at: '2026-12-20T00:00:00Z', provider: 'codex', pinned: false },
      { id: 'general', project_id: null, title: '일반 질문', updated_at: '2026-12-31T05:00:00Z', provider: 'codex', pinned: false },
    ];
    const turn = { question: '질문 원문', excerpts: [], answer: '답변 **원문**', asked_at: '2026-12-20T00:00:00Z', answered_at: '2026-12-20T00:01:00Z' };
    Object.assign(window, { __TAURI_INTERNALS__: {
      transformCallback: () => 1,
      async invoke(_: string, { op, args }: { op: string; args: Record<string, unknown> }) {
        switch (op) {
          case 'get_settings': return { custom_menus: [menu] };
          case 'list_projects': return [{ id: 'local', name: '내 프로젝트', path: '/local' }];
          case 'list_documents': return [doc];
          case 'get_document': return doc;
          case 'get_document_links': return { links: [], backlinks: [], unresolved: [] };
          case 'save_document':
            if (doc.revision !== args.revision) throw Error('conflict');
            doc = { ...doc, ...args, revision: doc.revision + 1 };
            return doc;
          case 'save_menu':
            menu = args as CustomMenu;
            sessionStorage.setItem('menu', JSON.stringify(menu));
            return menu;
          case 'ai_status': return [];
          case 'list_ai_chats': return chats.filter(chat => chat.project_id === args.project_id &&
            (!args.query || (chat.id === 'project' ? turn.answer : chat.title).includes(String(args.query))));
          case 'pin_ai_chat': chats.find(chat => chat.id === args.id)!.pinned = Boolean(args.pinned); return null;
          case 'get_ai_chat': return [turn];
          case 'get_index_status': return null;
          case 'count_pending_reviews': return 0;
          case 'get_activity': return { changes: 0, approvals: [] };
          default: return [];
        }
      },
    } });
  });
  await page.setViewportSize({ width: 1440, height: 860 });
  await page.goto('/');
});

test('기존 표에 간트와 달력을 추가하고 날짜·본문·기본 보기를 유지한다', async ({ page }) => {
  const open = page.locator('.nav-item').filter({ hasText: '개발 일정' });
  await open.click();
  const dialog = page.getByRole('dialog');
  const add = async (name: string, primary = false) => {
    await page.getByRole('button', { name: '보기 추가' }).click();
    await dialog.getByRole('button', { name, exact: true }).click();
    if (primary) await dialog.getByLabel('기본 보기로 지정').check();
    await dialog.getByRole('button', { name: '저장' }).click();
    await expect(dialog).toHaveCount(0);
  };
  await add('간트 차트', true);
  const bar = page.locator('.gantt-bar');
  await expect(bar).toHaveCSS('background-color', 'rgb(16, 185, 129)');
  await expect(bar).toHaveCSS('width', '210px');
  const drag = async (target: Locator, x: number) => {
    const box = (await target.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width / 2 + x, box.y + box.height / 2, { steps: 4 });
    await page.mouse.up();
  };
  await drag(bar, 42);
  await expect(bar).toHaveAttribute('title', /2026-12-30 – 2027-01-03/);
  await drag(bar.locator('[data-drag=end]'), 42);
  await expect(bar).toHaveAttribute('title', /2026-12-30 – 2027-01-04/);
  await page.getByLabel('일정 변경 실행 취소').click();
  await expect(bar).toHaveAttribute('title', /2026-12-30 – 2027-01-03/);
  await page.getByLabel('일정 변경 다시 실행').click();
  await expect(bar).toHaveAttribute('title', /2026-12-30 – 2027-01-04/);
  await bar.click();
  await expect(page.locator('.document-sheet')).toContainText('본문');
  await page.getByRole('button', { name: '목록으로' }).click();
  await page.getByLabel('시간 단위').selectOption('week');
  await expect(bar).toHaveCSS('width', '84px');
  await add('달력');
  await expect(page.locator('.calendar-event').first()).toHaveText('서버');
  await page.locator('.view-tabs').getByRole('button', { name: '표', exact: true }).click();
  await expect(page.locator('.menu-table')).toContainText('2027-01-04');
  await page.reload();
  await open.click();
  await expect(bar).toBeVisible();
});

test('프로젝트·일반 대화 최근순, 고정, 본문 검색과 원문 복사', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.locator('.nav-item').filter({ hasText: 'AI 채팅' }).click();
  const titles = page.locator('.ai-record strong');
  await expect(titles).toHaveText(['일반 질문', '개발 계획']);
  await page.getByLabel('상단 고정 개발 계획').click();
  await expect(titles).toHaveText(['개발 계획', '일반 질문']);
  await page.getByLabel('고정 해제 개발 계획').click();
  await expect(titles).toHaveText(['일반 질문', '개발 계획']);
  await page.getByPlaceholder('제목과 대화 내용 검색').fill('답변');
  await expect(titles).toHaveText(['개발 계획']);
  await expect(page.locator('.ai-turn time')).toHaveCount(2);
  await page.getByLabel('답변 복사').click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe('답변 **원문**');
  await page.getByLabel('대화 전체 복사').click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toContain('질문 원문');
});

test('메뉴 편집에서 날짜 연결을 유지하고 빈 칸 드래그로 기간을 채운다', async ({ page }) => {
  await page.locator('.nav-item').filter({ hasText: '개발 일정' }).click();
  await page.getByRole('button', { name: '메뉴 편집', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: '간트 차트', exact: true }).click();
  await expect(dialog.getByRole('combobox', { name: '시작일', exact: true })).toHaveValue('시작일');
  await expect(dialog.getByRole('combobox', { name: '종료일', exact: true })).toHaveValue('종료일');
  await dialog.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.locator('.gantt-bar')).toBeVisible();
  const lane = (await page.locator('.gantt-lane').last().boundingBox())!;
  const origin = (await page.locator('.gantt-bar').boundingBox())!;
  await page.mouse.move(origin.x + 21, lane.y + 22);
  await page.mouse.down();
  await page.mouse.move(origin.x + 105, lane.y + 22, { steps: 5 });
  await page.mouse.up();
  await expect(page.getByLabel('시작일', { exact: true })).toHaveValue('2026-12-29');
  await expect(page.getByLabel('종료일', { exact: true })).toHaveValue('2026-12-31');
  await page.getByRole('textbox', { name: '작업명', exact: true }).fill('일정 추가');
  await expect(page.getByRole('textbox', { name: '제목', exact: true })).toHaveValue('일정 추가');
});

test('간트를 읽기 전용으로 설정해도 일정 내용을 열 수 있다', async ({ page }) => {
  await page.locator('.nav-item').filter({ hasText: '개발 일정' }).click();
  await page.getByRole('button', { name: '보기 추가' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: '간트 차트' }).click();
  await dialog.getByLabel('일정 편집 허용').uncheck();
  await dialog.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.locator('.schedule-add')).toHaveCount(0);
  await page.locator('.gantt-bar').click();
  await expect(page.locator('.document-sheet')).toContainText('본문');
  await expect(page.getByRole('button', { name: '편집', exact: true })).toHaveCount(0);
});
