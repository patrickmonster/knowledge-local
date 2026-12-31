import { describe, expect, it } from 'vitest';
import { toolResult } from '../src/features/menuRuntime';
import { menuPrompt, readProposal } from '../src/menuGuide';
import { example } from './menuFixture';
import { menuBody, splitBody } from '../src/menus';

describe('menu guide', () => {
  const draft = example.menu!;

  it('언어와 이전 제안을 전달하고 사용자 요청을 지침과 분리한다', () => {
    const request = '수량도 입력하고 싶어';
    const prompt = JSON.parse(menuPrompt('ko', request, example));
    expect(prompt.question).toContain('Korean');
    expect(prompt.question).not.toContain(request);
    expect(prompt).toMatchObject({ request, previous: example });
  });

  it('추가 질문만 있는 응답과 코드 블록을 허용하고 메뉴 ID를 가져오지 않는다', () => {
    const next = { summary: '기록 단위를 정해요.', question: '거래처별로 관리할까요?', menu: null };
    expect(readProposal(JSON.stringify(next))).toEqual(next);
    expect(readProposal(JSON.stringify({ ...next, question: '' }))).toBeUndefined();
    const answer = JSON.stringify({ ...example, menu: { ...draft, id: 'existing' } });
    expect(readProposal('```json\n' + answer + '\n```')).toEqual(example);
    expect(readProposal('not json')).toBeUndefined();
  });

  it.each(['table', 'cards', 'progress', 'list'])('화면 구성을 문서 필드로 변환한다 (%s)', layout => {
    const proposal = { ...example, menu: { ...draft, layout, fields: [...draft.fields, { name: '상태', type: 'select', options: ['대기', '완료'] }] } };
    const menu = readProposal(JSON.stringify(proposal))!.menu!;
    expect(menu).toEqual(proposal.menu);
    const body = splitBody(menuBody({ ...menu, id: 'new' }));
    expect(body.properties.map(([key]) => key)).toEqual(menu.fields.map(field => field.name));
    expect(body.content).toBe(menu.template);
  });

  it.each([
    { layout: 'progress' }, { layout: 'custom' }, { html: 5 }, { icon: 'not-an-icon' }, { name: ' ' }, { template: null }, { fields: [null] },
    { fields: [{ name: '기한', type: 'formula' }] },
    { fields: [{ name: '기한:', type: 'date' }] },
    { fields: [{ name: '기한\n담당자', type: 'date' }] },
    { fields: [{ name: '기한', type: 'date' }, { name: ' 기한 ', type: 'text' }] },
    ...[[], [''], ['a', ' a'], ['a,b'], [1]].map(options => ({ fields: [{ name: '단계', type: 'select', options }] })),
  ])('편집기에서 보존할 수 없는 구성은 거부한다 (%j)', patch => {
    expect(readProposal(JSON.stringify({ ...example, menu: { ...draft, ...patch } }))).toBeUndefined();
  });
});

describe('menu libraries', () => {
  const tool = { label: '거리 계산', packages: ['@turf/distance@7.2.0'], code: 'return {message:"ok"}' };
  const proposal = (packages: string[]) => readProposal(JSON.stringify({
    ...example, menu: { ...example.menu, tool: { ...tool, packages } },
  }));

  it('정확한 패키지 버전을 지정하고 임의 주소나 중복된 의존성을 거부한다', () => {
    expect(proposal(tool.packages)?.menu?.tool).toEqual(tool);
    for (const packages of [[], ['dayjs'], ['dayjs@latest'], ['../a@1.2.3'], ['https://example.org/a@1.2.3'],
      ['a@1.0.0', 'a@2.0.0'], ['a', 'b', 'c', 'd', 'e'].map(name => name + '@1.0.0')]) {
      expect(proposal(packages)).toBeUndefined();
    }
  });

  it('정의된 필드에 맞는 값만 반영하고 표시 결과는 별도로 반환한다', () => {
    const fields = [...example.menu.fields, { name: '기한', type: 'date' as const }];
    expect(toolResult({ fields: { 수량: 2 }, message: '완료' }, fields)).toEqual({ fields: { 수량: '2' }, message: '완료' });
    for (const output of [{}, { fields: { 없는필드: 2 } }, { fields: { 수량: '0x11' } }, { fields: { 기한: '2027-02-29' } },
      { fields: { '제품 코드': '코드\n수량: 10' } }, { svg: '<script></script>' }]) {
      expect(() => toolResult(output, fields)).toThrow();
    }
  });
});
