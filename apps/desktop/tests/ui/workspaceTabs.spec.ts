import { expect, test } from '@playwright/test';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const project = { id: 'project', name: '프로젝트 A', path: '/a' };
    const doc = { id: 'doc', title: '참고 자료', kind: 'note', status: 'active', body: '그래프에서 연결한 문서', revision: 1 };
    const node = { id: 'node', document_id: doc.id, label: doc.title, kind: 'document' };
    localStorage.setItem('knowledge.project', project.id);
    Object.assign(window, { __TAURI_INTERNALS__: {
      transformCallback: () => 1,
      async invoke(_command: string, { op, args }: { op: string; args: Record<string, unknown> }) {
        switch (op) {
          case 'list_projects': return [project, { id: 'other', name: '프로젝트 B', path: '/b' }];
          case 'get_activity': return { changes: 0, approvals: [] };
          case 'get_index_status': return null;
          case 'get_settings': return JSON.parse(localStorage.getItem('test.settings') ?? '{}');
          case 'save_settings': localStorage.setItem('test.settings', JSON.stringify(args)); return args;
          case 'get_graph': return { nodes: [], edges: [] };
          case 'get_document_graph': return { nodes: [node], edges: [], truncated: args.depth === 3 };
          case 'list_documents': return args.project_id === project.id ? [doc] : [];
          case 'get_document': return doc;
          case 'get_document_links': return { links: [], backlinks: [], unresolved: [] };
          case 'get_embedding_status': return { ready: false };
          case 'get_autostart': return false;
          case 'count_pending_reviews': return 0;
          case 'save_document': localStorage.setItem('test.saved', String(args.title)); return { ...doc, ...args };
          case 'list_due_rechecks':
          case 'list_tags':
          case 'list_attachments':
          case 'get_document_templates':
          case 'list_backups':
          case 'ai_status': return [];
          default: throw new Error(op);
        }
      },
    } });
  });
  await page.goto('/');
});

test('그래프 참고 문서는 새 탭에서 열리고 그래프 선택과 캔버스가 유지된다', async ({ page }) => {
  await page.getByRole('button', { name: '지식 그래프', exact: true }).click();
  await page.getByRole('button', { name: '문서 관계' }).click();
  const suggest = page.getByRole('checkbox', { name: '추천 연결' });
  await suggest.check();
  await page.getByText('노드 (1)').click();
  await page.getByRole('button', { name: '참고 자료', exact: true }).click();
  await page.getByRole('button', { name: '노드 중심으로 보기' }).click();
  const depth = page.getByRole('combobox', { name: '탐색 깊이' });
  await depth.selectOption('3');
  await expect(page.getByText('그래프 일부 표시')).toBeVisible();
  const layers = page.locator('.graph-canvas canvas');
  // 단일 노드와 라벨의 범위가 같은지 확인한다. 캔버스 안티앨리어싱은 제외한다.
  const bounds = () => layers.evaluateAll(elements => elements.flatMap(element => {
    const canvas = element as HTMLCanvasElement;
    if (!canvas.width || !canvas.height) return [];
    const pixels = canvas.getContext('2d')!.getImageData(0, 0, canvas.width, canvas.height).data;
    let first = -1, last = -1;
    for (let i = 3; i < pixels.length; i += 4) {
      if (pixels[i] !== 255) continue;
      if (first === -1) first = i;
      last = i;
    }
    return first < 0 ? [] : [first, last];
  }));
  await expect.poll(bounds).not.toEqual([]);
  const original = await bounds();
  await page.getByRole('button', { name: '축소', exact: true }).click();
  await expect.poll(bounds).not.toEqual(original);
  const canvas = await layers.first().elementHandle();
  const before = await bounds();
  const open = page.getByRole('button', { name: '문서 열기', exact: true });
  await open.click();
  await expect(page.getByRole('tab', { name: '참고 자료', selected: true })).toBeVisible();
  await expect(page.getByText('그래프에서 연결한 문서')).toBeVisible();
  await page.getByRole('tab', { name: '지식 그래프' }).click();
  await expect(suggest).toBeChecked();
  await expect(depth).toHaveValue('3');
  await expect(page.getByRole('heading', { name: '참고 자료' })).toBeVisible();
  expect(await canvas.evaluate(element => element.isConnected)).toBe(true);
  await expect.poll(bounds).toEqual(before);
  await open.click();
  await expect(page.getByRole('tab')).toHaveCount(2);
  await page.reload();
  await expect(page.getByRole('tab', { name: '참고 자료', selected: true })).toBeVisible();
  await expect(page.getByText('그래프에서 연결한 문서')).toBeVisible();
  await page.getByRole('button', { name: '지식 그래프', exact: true }).click();
  await expect(suggest).toBeChecked();
  await expect(page.getByRole('heading', { name: '참고 자료' })).toBeVisible();
  await expect.poll(bounds).toEqual(before);
  await expect(depth).toHaveValue('3');
  await page.getByRole('button', { name: '탭 닫기 · 참고 자료' }).click();
  await expect(depth).toHaveValue('3');
});

test('기본 한도 10개, 설정 저장, 한도 하향 시 기존 탭 보존과 재시작 후 적용', async ({ page }) => {
  const add = page.getByRole('button', { name: '새 탭', exact: true });
  const tabs = page.getByRole('tab');
  for (let index = 1; index <= 10; index++) await add.click();
  await expect(tabs).toHaveCount(10);
  await expect(page.getByText(/탭 한도에 도달/)).toBeVisible();
  await page.getByRole('button', { name: '설정', exact: true }).click();
  const limit = page.getByRole('spinbutton', { name: '최대 탭 수' });
  await expect(limit).toHaveValue('10');
  const save = page.locator('form').filter({ has: limit }).getByRole('button', { name: '저장' });
  for (const value of ['0', '2.5', '']) {
    await limit.fill(value);
    await expect(save).toBeDisabled();
  }
  await limit.fill('11');
  await save.click();
  await expect(page.getByText('10 / 11')).toBeVisible();
  await add.click();
  await expect(tabs).toHaveCount(11);
  await page.getByRole('tab', { name: '설정' }).click();
  await limit.fill('2');
  await save.click();
  await expect(page.getByText('11 / 2')).toBeVisible();
  await add.click();
  await expect(tabs).toHaveCount(11);
  await page.reload();
  await expect(limit).toHaveValue('2');
  await expect(tabs).toHaveCount(11);
  await add.click();
  await expect(page.getByText(/탭 한도에 도달/)).toBeVisible();
  await expect(tabs).toHaveCount(11);
});

test('다른 탭의 프로젝트 전환과 단축키가 초안에 영향을 주지 않고 닫을 때 확인한다', async ({ page }) => {
  await page.getByRole('button', { name: '새 문서', exact: true }).first().click();
  const title = page.getByRole('textbox', { name: '제목', exact: true });
  await title.fill('남겨 둘 초안');
  await page.getByRole('button', { name: '지식 문서', exact: true }).click({ modifiers: ['ControlOrMeta'] });
  await expect(page.getByRole('tab')).toHaveCount(2);
  await page.locator('.project-trigger').click();
  await page.getByRole('button', { name: /프로젝트 B/ }).click();
  await page.keyboard.press('Control+n');
  await title.fill('두 번째 초안');
  await page.keyboard.press('Control+s');
  await expect.poll(() => page.evaluate(() => localStorage.getItem('test.saved'))).toBe('두 번째 초안');
  await page.getByRole('tab').first().click();
  await expect(page.locator('.project-trigger')).toContainText('프로젝트 A');
  await expect(title).toHaveValue('남겨 둘 초안');
  await page.getByRole('tab').last().click();
  await page.getByRole('button', { name: '탭 닫기 · 새 문서' }).first().click();
  await page.getByRole('dialog').getByRole('button', { name: '취소' }).click();
  await page.getByRole('tab').first().click();
  await expect(title).toHaveValue('남겨 둘 초안');
  await page.keyboard.press('Control+w');
  await page.getByRole('dialog').getByRole('button', { name: '변경사항 버리기' }).click();
  await expect(page.getByRole('tab')).toHaveCount(1);
});

test('탭 한도에 도달해도 그래프를 덮어쓰지 않는다', async ({ page }) => {
  await page.evaluate(() => localStorage.setItem('test.settings', JSON.stringify({ tab_limit: 2 })));
  await page.reload();
  await expect(page.getByText('1 / 2')).toBeVisible();
  await page.getByRole('button', { name: '지식 그래프', exact: true }).click();
  await page.keyboard.press('Control+t');
  await page.getByRole('tab', { name: '지식 그래프' }).click();
  await page.getByRole('button', { name: '문서 관계' }).click();
  await page.getByText('노드 (1)').click();
  await page.getByRole('button', { name: '참고 자료', exact: true }).click();
  const open = page.getByRole('button', { name: '문서 열기', exact: true });
  await open.click();
  await expect(page.getByText(/탭 한도에 도달/)).toBeVisible();
  await expect(page.getByRole('tab', { name: '지식 그래프', selected: true })).toBeVisible();
  await page.getByRole('button', { name: '탭 닫기 · 통합 검색' }).click();
  await open.click();
  await expect(page.getByRole('tab', { name: '참고 자료', selected: true })).toBeVisible();
});
