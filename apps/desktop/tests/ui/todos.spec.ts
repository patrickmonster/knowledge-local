import { expect, test } from '@playwright/test';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('knowledge.route', 'todo');
    const project = { id: 'p1', name: 'Lorely', path: '/work/lorely' };
    const now = new Date();
    const date = (days: number) => new Date(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate() + days)).toISOString().slice(0, 10);
    const todo = (id: string, title: string, status: string, metadata: Record<string, unknown> = {}) =>
      ({ id, title, status, metadata, project_id: project.id, kind: 'todo', body: '테스트 상세', revision: 1, updated_at: date(-1) });
    const rows = [
      { ...todo('1', '작가용 크레딧 가격 검토', 'in_progress', { priority: 'high', category: '결제', start_date: date(0), due_date: date(3), progress: 50 }), subtask_count: 2, subtasks_completed: 0, session_id: '9b34f119-1255' },
      todo('2', '쿠폰 적용 기준 정리', 'in_progress', { category: '결제', parent_id: '1' }),
      todo('3', '결제 화면 문구 검토', 'in_progress', { category: '디자인', parent_id: '1' }),
      { ...todo('4', '음성 생성 오류 재현', 'in_review', { priority: 'high', category: '음성', start_date: date(1), due_date: date(6) }), open_blocker_count: 2, issue_count: 1 },
      { ...todo('5', '모바일 기기별 로그인 확인', 'checklist', { category: '인증', due_date: date(4) }), stale: true, idle_days: 16 },
      todo('6', '도움말 문서 작성', 'not_started', { category: '문서', priority: 'low', start_date: date(4), due_date: date(8) }),
      todo('7', '이전 가격표 삭제', 'completed', { category: '결제', resolution: 'dropped', resolution_note: '기록 유지', completed_at: date(-2) }),
      todo('8', '접근성 검토', 'completed', { category: '디자인', resolution: 'done', completed_at: date(-1) }),
    ];
    Object.assign(window, { __TAURI_INTERNALS__: {
      transformCallback: () => 1,
      async invoke(_cmd: string, { op, args }: { op: string; args: Record<string, string> }) {
        switch (op) {
          case 'list_projects': return [project];
          case 'get_settings': return {};
          case 'get_activity': return { changes: 0, approvals: [] };
          case 'get_index_status': return null;
          case 'list_ai_chats': case 'list_todo_chats': return [];
          case 'list_todos': return rows.filter(row => args.status === 'active' ? row.status !== 'completed' : !args.status || row.status === args.status);
          case 'get_entry': return rows.find(row => row.id === args.id);
          case 'list_issues': return [{ id: 'i', title: '웹 결제 정책 확인', status: 'open', body: '쿠폰과 적립금을 함께 쓸 수 있나요?', metadata: { issue_kind: 'question' } }];
          case 'move_todo': {
            const item = rows.find(row => row.id === args.id)!;
            item.status = args.status || item.status;
            return item;
          }
          default: throw new Error(op);
        }
      },
    } });
  });
  await page.goto('/');
  await expect(page.getByRole('heading', { name: '할 일 보드' })).toBeVisible();
});

test('목록 트리와 필터, 그룹별 추가, 완료 전환 및 폐기 사유', async ({ page }) => {
  const row = page.locator('.todo-row');
  await expect(row).toHaveCount(6);
  await page.getByRole('button', { name: '하위 · 작가용 크레딧 가격 검토' }).click();
  await expect(row).toHaveCount(4);
  await page.getByRole('button', { name: '하위 · 작가용 크레딧 가격 검토' }).click();
  await page.getByLabel('분류', { exact: true }).selectOption('결제');
  await expect(row).toHaveCount(2);
  await page.getByLabel('분류', { exact: true }).selectOption('');
  await page.getByLabel(/14일/).check();
  await expect(row).toHaveCount(1);
  await page.getByLabel(/14일/).uncheck();
  await page.getByRole('button', { name: '검토 대기 · 새 할 일' }).click();
  await expect(page.getByRole('combobox', { name: '상태', exact: true })).toHaveValue('in_review');
  await page.locator('.entry-editor .mobile-back').click();
  await page.getByRole('checkbox', { name: /완료 상태 · 도움말/ }).click();
  await expect(row).toHaveCount(5);
  await page.getByRole('button', { name: '완료', exact: true }).click();
  await expect(page.locator('.todo-table-row')).toHaveCount(3);
  await page.getByLabel('종료 유형', { exact: true }).selectOption('dropped');
  await expect(page.locator('.todo-table-row')).toHaveText([/이전 가격표 삭제.*기록 유지/]);
});

test('보드의 상태 이동, 타임라인 기간 및 상세 보기 복원', async ({ page }) => {
  await page.getByRole('button', { name: '보드', exact: true }).click();
  const board = page.locator('.workflow-board');
  const card = board.locator('.workflow-card').filter({ hasText: '도움말 문서 작성' });
  const lane = board.locator('[data-status="in_progress"]');
  await card.dragTo(lane.locator('h2'));
  await expect(lane.locator('.workflow-card')).toHaveCount(4);
  await page.getByRole('button', { name: '타임라인', exact: true }).click();
  await expect(page.locator('.todo-bar')).toHaveCount(4);
  await page.getByLabel('표시 기간').selectOption('28');
  await page.getByRole('button', { name: '다음 기간' }).click();
  await expect(page.locator('.todo-bar')).toHaveCount(0);
  await page.getByRole('button', { name: '오늘', exact: true }).click();
  await expect(page.locator('.todo-bar')).toHaveCount(4);
  await page.locator('.todo-calendar-row').first().click();
  await page.reload();
  await expect(page.locator('.entry-editor h1')).toHaveText('작가용 크레딧 가격 검토');
  await page.locator('.entry-editor .mobile-back').click();
  await expect(page.getByRole('button', { name: '타임라인', exact: true })).toHaveAttribute('aria-pressed', 'true');
});
