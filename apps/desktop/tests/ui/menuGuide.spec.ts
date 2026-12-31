import { expect, test, type Page } from '@playwright/test';
import type { AiRequest } from '../../src/api';
import { example } from '../menuFixture';

async function openEditor(page: Page, replies: string[] | null, sources?: Record<string, string>) {
  await page.addInitScript(({ answers, modules }) => {
    const calls: AiRequest[] = [];
    const menus: unknown[] = [];
    const records: Record<string, unknown>[] = [];
    localStorage.setItem('knowledge.route', 'documents');
    let cancel: (() => void) | undefined;
    Object.assign(window, { calls, menus, records, __TAURI_INTERNALS__: {
      transformCallback: () => 1,
      async invoke(command: string, { op, args }: { op: string; args: AiRequest }) {
        if (command === 'ai_ask') {
          calls.push(args);
          const answer = answers?.shift();
          if (answer === undefined) return new Promise((_, reject) => { cancel = () => reject('aiCancelled'); });
          return { answer };
        }
        switch (op) {
          case 'ai_cancel': cancel?.(); return null;
          case 'menu_libraries': {
            Object.assign(window, { libraryRequest: args });
            return modules;
          }
          case 'get_settings': return { custom_menus: menus };
          case 'list_projects': return [{ id: 'local', name: '내 프로젝트', path: '/local' }];
          case 'list_documents': return records;
          case 'get_document': return records[0];
          case 'get_document_links': return { links: [], backlinks: [], unresolved: [] };
          case 'save_document': {
            const item = { id: 'saved', revision: 1, updated_at: '2027-01-01', ...args };
            records.splice(0, 1, item);
            return item;
          }
          case 'get_index_status': return null;
          case 'count_pending_reviews': return 0;
          case 'get_document_templates':
          case 'list_due_rechecks':
          case 'list_tags': return [];
          case 'get_activity': return { changes: 0, approvals: [] };
          case 'ai_status': return answers ? [{ id: 'codex', state: 'aiReady' }] : [];
          case 'save_menu': menus.splice(0, 1, args); return args;
          default: throw new Error(op);
        }
      },
    } });
  }, { answers: replies, modules: sources });
  await page.goto('/');
  await page.getByRole('button', { name: '메뉴 추가', exact: true }).click();
  return page.getByRole('dialog');
}

async function startRecord(page: Page) {
  const dialog = await openEditor(page, [JSON.stringify(example)]);
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('입고 목록');
  await dialog.getByText('구성안 받기').click();
  await dialog.getByText('구성안 적용').click();
  const save = dialog.getByRole('button', { name: '저장', exact: true });
  await save.click();
  await page.getByLabel('제품 코드').fill('007');
  await page.getByLabel('수량').fill('15');
  return { dialog, save, edit: page.getByRole('button', { name: '메뉴 편집', exact: true }) };
}

test('목록으로 바꿨다가 표로 돌아와도 입력 중인 기록을 유지한다', async ({ page }) => {
  const { dialog, save, edit } = await startRecord(page);
  for (const name of ['목록', '표']) {
    await edit.click();
    await dialog.getByRole('button', { name, exact: true }).click();
    await save.click();
    await expect(dialog).toHaveCount(0);
    if (name === '목록') await expect(page.getByLabel('제품 코드')).toHaveCount(0);
  }
  await expect(page.getByLabel('제품 코드')).toHaveValue('007');
  await expect(page.getByLabel('수량')).toHaveValue('15');
});

test('필드 표시 이름을 여러 번 바꿔도 저장 키와 편집값을 유지한다', async ({ page }) => {
  const { dialog, save, edit } = await startRecord(page);
  await page.getByText('기록 추가').click();
  await expect(page.getByRole('cell', { name: '15', exact: true })).toBeVisible();
  for (const label of ['입고 수량', '입고 개수']) {
    await edit.click();
    await dialog.getByLabel('필드 이름 2').fill(label);
    await save.click();
    await expect(page.getByRole('columnheader', { name: label })).toBeVisible();
    await expect(page.getByRole('cell', { name: '15', exact: true })).toBeVisible();
  }
  await page.getByRole('button', { name: '007' }).click();
  await page.getByRole('button', { name: '편집', exact: true }).click();
  const quantity = page.getByRole('spinbutton', { name: '입고 개수' });
  await expect(quantity).toHaveValue('15');
  await quantity.fill('28');
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await page.getByRole('button', { name: '목록으로' }).click();
  await expect(page.getByRole('cell', { name: '28' })).toBeVisible();
  const body = await page.evaluate(() => (window as unknown as { records: { body: string }[] }).records[0].body);
  expect(body).toBe('---\n제품 코드: 007\n수량: 28\n---\n\n## 메모');
});

test('스크린샷을 한 번만 보내고 확인 질문에 답한 뒤 편집기에서 저장한다', async ({ page }) => {
  const dialog = await openEditor(page, [
    JSON.stringify({ summary: '입력 방식을 정해요.', question: '어떻게 기록할까요?', choices: ['스캔할 때마다', '하루에 한 번'], menu: null }),
    JSON.stringify({ ...example, question: '' }),
  ]);
  await dialog.getByText('AI와 메뉴 만들기').click();
  const image = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
  await dialog.getByRole('textbox').fill('바코드를 찍는 화면을 만들고 싶어요.');
  await dialog.getByRole('textbox').evaluate((input, data) => {
    const clipboardData = new DataTransfer();
    const bytes = Uint8Array.from(atob(data), char => char.charCodeAt(0));
    clipboardData.items.add(new File([bytes], 'order.png', { type: 'image/png' }));
    input.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true }));
  }, image);
  await dialog.getByText('구성안 받기').click();
  await expect(dialog.getByText('어떻게 기록할까요?')).toBeVisible();
  await expect(dialog.getByText('구성안 적용')).toHaveCount(0);
  await dialog.getByRole('button', { name: '스캔할 때마다' }).click();
  await dialog.getByText('구성안 받기').click();
  await dialog.getByLabel('제품 코드').fill('001234');
  await dialog.getByText('추가해 보기').click();
  await expect(dialog.getByRole('table')).toContainText('001234');
  expect(await page.evaluate(() => (window as unknown as { records: unknown[] }).records)).toHaveLength(0);
  await dialog.getByText('구성안 적용').click();
  await expect(dialog.getByLabel('메뉴 이름')).toHaveValue('입고 기록');
  await expect(dialog.getByLabel('필드 이름 1')).toHaveValue('제품 코드');
  await expect(dialog.getByLabel('본문 템플릿')).toHaveValue(example.menu!.template);
  const calls = await page.evaluate(() => (window as unknown as { calls: AiRequest[] }).calls);
  expect(calls).toHaveLength(2);
  expect(calls[0]).toMatchObject({ images: [image], project_id: null });
  expect(calls[1].images).toEqual([]);
  expect(JSON.parse(calls[1].prompt)).toMatchObject({ originalRequest: '바코드를 찍는 화면을 만들고 싶어요.', previous: { question: '어떻게 기록할까요?' }, request: '스캔할 때마다' });
  expect(await page.evaluate(() => (window as unknown as { menus: unknown[] }).menus)).toHaveLength(0);
  await dialog.getByLabel('메뉴 이름').fill('입고 현황');
  await dialog.getByRole('button', { name: '저장', exact: true }).click();
  await expect(page.getByRole('button', { name: '입고 현황', exact: true })).toBeVisible();
  await expect(page.getByRole('heading', { name: '제품 확인' })).toBeVisible();
  await page.getByLabel('제품 코드').fill('00456');
  await page.getByLabel('수량').fill('3');
  await page.getByText('기록 추가').click();
  await expect(page.getByRole('table')).toContainText('00456');
  const record = await page.evaluate(() => (window as unknown as { records: unknown[] }).records[0]);
  expect(record).toMatchObject({ project_id: 'local', kind: expect.stringMatching(/^menu:/), title: '00456',
    body: '---\n제품 코드: 00456\n수량: 3\n---\n\n## 메모' });
  await page.getByRole('button', { name: '00456' }).click();
  await expect(page.getByRole('heading', { name: '00456' })).toBeVisible();
  await page.getByRole('button', { name: '편집', exact: true }).click();
  await page.getByRole('spinbutton', { name: '수량' }).fill('12');
  await page.getByRole('button', { name: '저장', exact: true }).click();
  await page.getByRole('button', { name: '목록으로' }).click();
  await expect(page.getByRole('table')).toContainText('00456');
  await expect(page.getByRole('cell', { name: '12', exact: true })).toBeVisible();
});

test('잘못된 응답을 거부하고 직접 입력한 내용을 보존한다', async ({ page }) => {
  const dialog = await openEditor(page, ['invalid']);
  await dialog.getByLabel('메뉴 이름').fill('영업');
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('고객 목록');
  await dialog.getByText('구성안 받기').click();
  await expect(dialog.getByRole('alert')).toContainText('메뉴 형식');
  await expect(dialog.getByRole('textbox')).toHaveValue('고객 목록');
  await dialog.getByText('직접 입력으로 돌아가기').click();
  await expect(dialog.getByLabel('메뉴 이름')).toHaveValue('영업');
});

test('직접 설정한 단계와 카드 미리보기가 같은 필드를 쓴다', async ({ page }) => {
  const dialog = await openEditor(page, null);
  await dialog.getByRole('button', { name: '단계형' }).click();
  await expect(dialog.getByLabel('필드 이름 2')).toHaveValue('진행 단계');
  await expect(dialog.locator('[aria-current=step]')).toHaveCount(2);
  await dialog.getByRole('button', { name: '카드' }).click();
  await expect(dialog.locator('.menu-cards')).toContainText('진행 중');
});

test('수정 요청을 취소해도 앞서 받은 구성안은 남는다', async ({ page }) => {
  const dialog = await openEditor(page, [JSON.stringify(example)]);
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('제품 관리');
  await dialog.getByText('구성안 받기').click();
  await dialog.getByLabel('답변 또는 수정 요청').fill('상태 추가');
  await dialog.getByText('구성안 수정').click();
  await dialog.getByRole('button', { name: '취소', exact: true }).click();
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  await dialog.getByText('구성안 적용').click();
  await expect(dialog.getByLabel('메뉴 이름')).toHaveValue('입고 기록');
});

test('내장 인식기로 EAN-8 이미지를 읽고 사용자 HTML의 스크립트와 외부 리소스를 제외한다', async ({ page }) => {
  const html = '<section onclick="alert(1)"><h2>읽기</h2><script>alert(2)</script><img src="https://example.invalid/x"><menu-field name="제품 코드"></menu-field></section>';
  const dialog = await openEditor(page, [JSON.stringify({ ...example, menu: { ...example.menu, html } })]);
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('코드를 찍어서 저장');
  await dialog.getByText('구성안 받기').click();
  await expect(dialog.getByText('읽기', { exact: true })).toBeVisible();
  await expect(dialog.locator('.menu-capture :is([onclick],script,img)')).toHaveCount(0);
  await expect(dialog.getByLabel('수량')).toBeVisible();
  await dialog.locator('.menu-code input[type=file]').evaluate(async node => {
    // EAN-8 12345670. Draw the test bars independently from the decoder.
    const bits = '101' + '0011001' + '0010011' + '0111101' + '0100011' + '01010' +
      '1001110' + '1010000' + '1000100' + '1110010' + '101';
    const canvas = document.createElement('canvas');
    canvas.width = 400;
    canvas.height = 180;
    const ctx = canvas.getContext('2d')!;
    ctx.fillStyle = 'white';
    ctx.fillRect(0, 0, 400, 180);
    ctx.fillStyle = 'black';
    [...bits].forEach((bit, index) => { if (bit === '1') ctx.fillRect(60 + index * 4, 10, 4, 160); });
    const blob = await new Promise<Blob>(resolve => canvas.toBlob(value => resolve(value!)));
    const files = new DataTransfer();
    files.items.add(new File([blob], 'ean.png', { type: 'image/png' }));
    (node as HTMLInputElement).files = files.files;
    node.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await expect(dialog.getByLabel('제품 코드')).toHaveValue('12345670');
});

test('카메라는 사용자 요청으로만 열리고 미리보기를 떠나면 중지된다', async ({ page }) => {
  await page.addInitScript(() => {
    const canvas = document.createElement('canvas');
    const fake = canvas.captureStream(5);
    Object.assign(window, { cameraStream: fake, requested: false });
    Object.defineProperty(navigator.mediaDevices, 'getUserMedia', { value: async () => {
      Object.assign(window, { requested: true });
      return fake;
    } });
  });
  const dialog = await openEditor(page, [JSON.stringify(example)]);
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('검수용 바코드');
  await dialog.getByText('구성안 받기').click();
  await expect(dialog.getByText('카메라 스캔')).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { requested: boolean }).requested)).toBe(false);
  await dialog.getByText('카메라 스캔').click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { requested: boolean }).requested)).toBe(true);
  await dialog.getByText('직접 입력으로 돌아가기').click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { cameraStream: MediaStream }).cameraStream.getTracks()[0].readyState)).toBe('ended');
});

const calculation = {
  name: '견적', icon: 'folder', layout: 'table', template: '',
  fields: [{ name: '품목', type: 'text' }, { name: '단가', type: 'number' }, { name: '합계', type: 'number' }],
  tool: {
    label: '합계 계산', packages: ['decimal.js@10.5.0'],
    code: `const price = new libs['decimal.js'].default(fields.단가);
return {fields:{합계:price.times(3).toString()}, message: '기록 ' + rows.length + '건'};`,
  },
};

test('AI가 선택한 패키지를 미리보기와 저장한 메뉴에서 실행한다', async ({ page, request }, info) => {
  let source = 'export default class Decimal { constructor(value){ this.n = +value } times(n){ return this.n * n } }';
  if (info.project.metadata.liveModules) {
    const response = await request.get('https://esm.sh/decimal.js@10.5.0/es2020/decimal.bundle.mjs');
    expect(response.ok()).toBeTruthy();
    source = await response.text();
  }
  const dialog = await openEditor(page, [JSON.stringify({ summary: '계산', question: '', menu: calculation })], { 'decimal.js': source });
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('단가 세 배를 계산하고 싶어요.');
  await dialog.getByText('구성안 받기').click();
  await dialog.getByRole('spinbutton', { name: '단가' }).fill('25');
  await dialog.getByRole('button', { name: '합계 계산' }).click();
  await expect(dialog.getByLabel('합계', { exact: true })).toHaveValue('75');
  expect(await page.evaluate(() => (window as unknown as { libraryRequest: unknown }).libraryRequest)).toEqual({ packages: calculation.tool.packages });
  await dialog.getByText('구성안 적용').click();
  await dialog.getByRole('button', { name: '저장', exact: true }).click();
  await page.getByLabel('품목').fill('예시');
  await page.getByLabel('단가').fill('4');
  await page.getByRole('button', { name: '합계 계산' }).click();
  await expect(page.getByLabel('합계', { exact: true })).toHaveValue('12');
  await page.getByText('기록 추가').click();
  await expect(page.getByRole('cell', { name: '12', exact: true })).toBeVisible();
  await page.getByLabel('단가').fill('7');
  await page.getByRole('button', { name: '합계 계산' }).click();
  await expect(page.locator('output')).toHaveText('기록 1건');
});

test('외부 패키지에 호스트 API를 노출하지 않고 무한 실행을 중단한다', async ({ page }) => {
  const tool = { ...calculation.tool, code: "if (fields.품목) while (true) {} return {message: libs['decimal.js'].check()};" };
  const dialog = await openEditor(page, [JSON.stringify({ summary: '도구', question: '', menu: { ...calculation, tool } })], {
    'decimal.js': "export const check = () => [typeof window,typeof document,typeof fetch,typeof process,typeof __TAURI_INTERNALS__].join(',')",
  });
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('도구');
  await dialog.getByText('구성안 받기').click();
  const action = dialog.getByRole('button', { name: '합계 계산' });
  await action.click();
  await expect(dialog.locator('output')).toHaveText('undefined,undefined,undefined,undefined,undefined');
  await dialog.getByLabel('품목').fill('중단');
  await action.click();
  await expect(dialog.getByRole('alert')).toBeVisible({ timeout: 8000 });
  await expect(action).toBeEnabled();
});

test('잘못된 패키지 구성은 직접 고르지 않아도 AI가 한 번 대체한다', async ({ page }) => {
  const failed = { ...calculation, tool: { ...calculation.tool, code: 'return )' } };
  const dialog = await openEditor(page, [failed, calculation].map(menu => JSON.stringify({ summary: '도구', question: '', menu })), {
    'decimal.js': 'export default class Decimal {}',
  });
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('견적 도구');
  await dialog.getByText('구성안 받기').click();
  await expect(dialog.getByRole('button', { name: '합계 계산' })).toBeEnabled();
  const calls = await page.evaluate(() => (window as unknown as { calls: AiRequest[] }).calls);
  expect(calls).toHaveLength(2);
  expect(JSON.parse(calls[1].prompt).request).toContain('different compatible package');
  expect(calls[1].images).toEqual([]);
});

test('한 메뉴에서 날짜와 지리 패키지를 조합해 결과를 표시한다', async ({ page, request }, info) => {
  const menu = {
    name: '이동 기록', icon: 'flag', layout: 'cards', template: '',
    fields: [{ name: '출발일', type: 'date' }, { name: '거리', type: 'number' }],
    tool: {
      label: '경로 요약', packages: ['dayjs@1.11.13', '@turf/distance@7.2.0'],
      code: `const date = libs.dayjs.default(fields.출발일).add(1, 'day').format('YYYY-MM-DD');
        const km = Math.round(libs['@turf/distance'].default([0,0], [0,1]));
        return {fields:{거리:km}, message:date, svg:'<svg xmlns="http://www.w3.org/2000/svg" width="120" height="10"><rect width="'+km+'" height="10"/></svg>'};`,
    },
  };
  const modules: Record<string, string> = {
    dayjs: "export default () => ({add:()=>({format:()=> '2027-01-01'})})",
    '@turf/distance': 'export default () => 111.195',
  };
  if (info.project.metadata.liveModules) {
    for (const spec of menu.tool.packages) {
      const name = spec.slice(0, spec.lastIndexOf('@'));
      const response = await request.get('https://esm.sh/' + spec + '/es2020/' + name.split('/').pop() + '.bundle.mjs');
      expect(response.ok()).toBeTruthy();
      modules[name] = await response.text();
    }
  }
  const dialog = await openEditor(page, [JSON.stringify({ summary: '경로', question: '', menu })], modules);
  await dialog.getByText('AI와 메뉴 만들기').click();
  await dialog.getByRole('textbox').fill('다음 날 도착일과 이동 거리를 표시해 줘');
  await dialog.getByText('구성안 받기').click();
  await dialog.getByLabel('출발일').fill('2026-12-31');
  await dialog.getByRole('button', { name: '경로 요약' }).click();
  await expect(dialog.locator('output')).toHaveText('2027-01-01');
  await expect(dialog.getByRole('spinbutton', { name: '거리' })).toHaveValue('111');
  await expect(dialog.getByRole('img', { name: '경로 요약' })).toHaveJSProperty('naturalWidth', 120);
});
