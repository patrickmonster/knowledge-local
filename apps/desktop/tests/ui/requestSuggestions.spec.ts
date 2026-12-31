import { expect, test, type Page } from '@playwright/test';
import type { Entry } from '../../src/api';

async function open(page: Page, route: 'aiChat' | 'skill' | 'rule', titles: string[] = []) {
  await page.addInitScript(({ start, titles }) => {
    localStorage.setItem('knowledge.route', start);
    const chat = { id: 'thread', project_id: 'p', provider: 'codex', title: '변경 사항', updated_at: '2026-01-01' };
    const entries: Entry[] = titles.map(title => ({
      id: title, title, project_id: 'p', kind: start === 'rule' ? 'rule' : 'skill',
      body: title + ' 본문', status: 'active', revision: 1, updated_at: '2026-01-01',
    }));
    const calls: string[] = [];
    let count = 2;
    Object.assign(window, { entries, calls, __TAURI_INTERNALS__: {
      transformCallback: () => 1,
      async invoke(command: string, { op, args }: { op: string; args: Entry & { chat_id?: string } }) {
        calls.push(command === 'ai_ask' ? command : op);
        if (command === 'ai_ask') return { answer: '답변' };
        switch (op) {
          case 'get_settings': return {};
          case 'list_projects': return [{ id: 'p', name: '테스트', path: '/local' }];
          case 'list_entries': return entries.filter(entry => entry.kind === args.kind);
          case 'save_entry': {
            if ('waitForSave' in window) await (window.waitForSave as () => Promise<void>)();
            const item = { ...args, id: 'entry', updated_at: '2026-01-02' };
            entries.push(item);
            return item;
          }
          case 'ai_terminal_access': return false;
          case 'ai_status': return [{ id: 'codex', state: 'aiReady' }];
          case 'list_ai_chats': return args.project_id ? [chat] : [];
          case 'get_ai_chat': return Array.from({ length: count }, () => ({ question: '변경 사항 요약해줘', answer: '답변', excerpts: [] }));
          case 'save_ai_turn': count++; return { ...chat, ...args };
          case 'recommend_entries': {
            if (args.project_id !== 'p' || (args.chat_id && args.chat_id !== chat.id)) throw new Error('scope');
            if (args.chat_id && count < 3) return [];
            const skill = { id: 'a1', ids: ['a1', 'a2', 'a3'], variants: ['바뀐 내용을 정리해 줘', '수정한 부분을 간략하게 알려줘'], kind: 'skill', command: '변경 사항 요약해줘', count: 3 };
            const rule = { id: 'b2', ids: ['b2', 'b3'], variants: ['한글로 대답해줘'], kind: 'rule', command: '항상 한국어로 답해줘', count: 4 };
            return args.chat_id ? [skill] : [rule, skill];
          }
          case 'get_activity': return { changes: 0, approvals: [] };
          case 'get_index_status': return null;
          case 'count_pending_reviews': return 0;
          default: throw new Error(op);
        }
      },
    } });
  }, { start: route, titles });
  await page.goto('/');
}

test('자동 선택된 스킬의 초안은 다른 항목으로 필터링해도 유지한다', async ({ page }) => {
  await open(page, 'skill', ['Alpha', 'Beta']);
  await page.getByRole('button', { name: '편집', exact: true }).click();
  const body = page.getByRole('textbox', { name: '본문', exact: true });
  await body.fill('수정 중');
  await page.getByRole('textbox', { name: '항목 필터링' }).fill('Beta');
  await expect(body).toHaveValue('수정 중');
  await page.getByRole('button', { name: /Beta/ }).click();
  await page.getByRole('dialog').getByRole('button', { name: '취소', exact: true }).click();
  await expect(body).toHaveValue('수정 중');
});

test('작업 규칙 저장이 끝날 때까지 입력을 잠근다', async ({ page }) => {
  let finish!: () => void;
  const saved = new Promise<void>(resolve => { finish = resolve; });
  await page.exposeFunction('waitForSave', () => saved);
  await open(page, 'rule', ['Alpha']);
  await page.getByRole('button', { name: '새 항목' }).click();
  await page.getByLabel('제목', { exact: true }).fill('새 규칙');
  const body = page.getByRole('textbox', { name: '본문', exact: true });
  await body.fill('저장할 본문');
  await page.getByRole('button', { name: '저장', exact: true }).click();
  const other = page.getByRole('button', { name: 'Alpha', exact: true });
  try {
    await expect(body).toBeDisabled();
    await expect(other).toBeDisabled();
    await expect(page.getByRole('button', { name: '새 항목' })).toBeDisabled();
  } finally { finish(); }
  await expect(page.getByRole('button', { name: '새 규칙', exact: true })).toBeVisible();
  await expect(body).toBeEditable();
  await expect(body).toHaveValue('저장할 본문');
  await other.click();
  await expect(body).toHaveValue('Alpha 본문');
});

test('같은 규칙을 다시 누르면 편집을 유지하고 다른 규칙을 열 때만 폐기를 확인한다', async ({ page }) => {
  await open(page, 'rule', ['Alpha', 'Beta']);
  const first = page.getByRole('button', { name: 'Alpha', exact: true });
  const body = page.getByRole('textbox', { name: '본문', exact: true });
  await first.click();
  await body.fill('수정 중');
  await first.click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toHaveCount(0);
  await expect(body).toHaveValue('수정 중');
  await page.getByRole('button', { name: 'Beta', exact: true }).click();
  await expect(dialog.getByRole('button', { name: '취소', exact: true })).toHaveCount(1);
  await dialog.getByRole('button', { name: '변경사항 버리기' }).click();
  await expect(body).toHaveValue('Beta 본문');
  await first.click();
  await expect(body).toHaveValue('Alpha 본문');
});

test('세 번째 요청을 저장한 후 추천하고, 검토한 내용만 선택한 유형으로 활성화한다', async ({ page }) => {
  await open(page, 'aiChat');
  const prompt = page.getByRole('textbox', { name: '질문을 입력하세요' });
  await expect(prompt).toBeVisible();
  await expect(page.getByText(/스킬 추천/)).toHaveCount(0);
  await prompt.fill('변경 사항 요약해줘');
  await prompt.press('Enter');
  await page.getByText('스킬 추천 · 3회 요청').click();
  const modal = page.getByRole('dialog');
  await expect(modal.getByRole('listitem')).toHaveText(['바뀐 내용을 정리해 줘', '수정한 부분을 간략하게 알려줘']);
  await expect(modal.getByLabel('지침')).toHaveValue('변경 사항 요약해줘');
  await modal.getByLabel('저장 유형').selectOption('rule');
  await modal.getByLabel('제목').fill('마무리');
  await modal.getByLabel('지침').fill('작업 후 변경 사항을 한 줄로 요약한다.');
  const entries = () => page.evaluate(() => (window as unknown as { entries: Entry[] }).entries);
  expect(await entries()).toHaveLength(0);
  await modal.getByText('작업 규칙으로 저장').click();
  await expect(modal).toHaveCount(0);
  expect(await entries()).toEqual([expect.objectContaining({
    project_id: 'p', status: 'active', kind: 'rule', title: '마무리', body: '작업 후 변경 사항을 한 줄로 요약한다.', metadata: { category: 'work' },
  })]);
  await expect(page.getByText(/스킬 추천/)).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { calls: string[] }).calls.filter(item => item === 'ai_ask'))).toHaveLength(1);
});

test('스킬 목록에서 추천을 저장하면 바로 목록에 나타난다', async ({ page }) => {
  await open(page, 'skill');
  await page.getByText('스킬 추천 · 3회 요청').click();
  const modal = page.getByRole('dialog');
  await modal.getByLabel('제목').fill('변경 요약');
  await modal.getByText('스킬로 저장').click();
  await expect(page.getByRole('button', { name: /변경 요약/ })).toBeVisible();
  await expect(page.getByText(/추천 ·/)).toHaveCount(0);
});

test('작업 규칙 검토를 취소하거나 추천을 숨겨도 저장되지 않는다', async ({ page }) => {
  await open(page, 'rule');
  const suggestion = page.getByText('작업 규칙 추천 · 4회 요청');
  await suggestion.click();
  await page.getByRole('dialog').getByText('취소', { exact: true }).click();
  await expect(suggestion).toBeVisible();
  await page.getByLabel('추천 숨기기').click();
  expect(await page.evaluate(() => localStorage.getItem('knowledge.skip.b3'))).toBe('1');
  await expect(suggestion).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { entries: Entry[] }).entries)).toHaveLength(0);
  await page.reload();
  await page.waitForFunction(() => (window as unknown as { calls: string[] }).calls.includes('recommend_entries'));
  await expect(suggestion).toHaveCount(0);
});
