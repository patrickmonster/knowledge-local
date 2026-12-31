import { describe, expect, it } from 'vitest';
import { joinBody, selectDefault, splitBody, type LayoutConfig, type MenuField } from '../src/menus';
import { readProposal } from '../src/menuGuide';
import { datedBody, iso, month, parseDay, scheduleConfig, scheduleRows, viewGroups } from '../src/features/scheduleModel';

const fields: MenuField[] = [
  { name: '작업명', type: 'text' }, { name: '시작일', label: '출발일', type: 'date' },
  { name: '종료일', type: 'date' }, { name: '상태', type: 'select', options: ['완료', '대기'] },
  { name: '브랜치', type: 'text' },
];
const item = (id: string, values: Record<string, string>) => ({ id, title: id, body: joinBody(Object.entries(values), '노트') });

describe('schedule views', () => {
  it('연말과 윤일에 현지 시간대와 무관하게 하루씩 이동한다', () => {
    expect(iso(parseDay('2026-12-31')! + 1)).toBe('2027-01-01');
    expect(iso(month(parseDay('2024-03-11')!) - 1)).toBe('2024-02-29');
    expect(parseDay('2026-02-29')).toBeUndefined();
  });
  it('저장 키, 본문, 미등록 필드를 유지하고 누락된 종료일은 하루로 본다', () => {
    const config = scheduleConfig(fields);
    const original = item('a', { 이전: '남김', 작업명: '서버', 시작일: '2026-12-31', 상태: '완료', 브랜치: 'main' });
    const [row] = scheduleRows([original], config);
    expect(row).toMatchObject({ title: '서버', subtitle: 'main', valid: true, color: '#10B981', start: row.end });
    const changed = datedBody(original.body, config, row.start! + 1, row.start! + 4);
    expect(splitBody(changed).content).toBe('노트');
    expect(Object.fromEntries(splitBody(changed).properties)).toMatchObject({ 이전: '남김', 시작일: '2027-01-01', 종료일: '2027-01-04' });
    expect(scheduleRows([item('b', { 시작일: '2026-12-31', 종료일: '2026-12-30' })], config)[0].valid).toBe(false);
  });
  it('상하위 작업, 담당자 중복, 의존성, 진행률과 연결을 계산하고 순환 참조를 종료한다', () => {
    const config: LayoutConfig = { startField: '날짜', parentField: '부모', milestoneField: '표시', dependencyField: '선행',
      progressField: '진행률', assigneeField: '담당', todoField: '할일', taskField: '이력' };
    const a = item('a', { 날짜: '2026-12-31', 담당: '김', 표시: 'true' });
    const b = item('b', { 날짜: '2026-12-31', 담당: '김', 부모: 'a', 진행률: '45%', 할일: 'todo', 이력: 'task' });
    const c = item('c', { 날짜: '2026-12-30', 선행: 'a, b' });
    const rows = scheduleRows([b, a, c], config);
    expect(rows[0]).toMatchObject({ id: 'a', milestone: true, conflict: true });
    expect(rows[1]).toMatchObject({ id: 'b', depth: 1, progress: 45, todo: 'todo', task: 'task', conflict: true });
    expect(rows[2]).toMatchObject({ links: ['a', 'b'], conflict: true });
    expect(scheduleRows([item('a', { 부모: 'b' }), b], config)).toHaveLength(2);
  });
  it('보기마다 필터, 그룹, 숫자 정렬, 수동 순서를 독립적으로 보관한다', () => {
    const rows = [item('a', { 상태: '진행 중', 순번: '10' }), item('b', { 상태: '진행 중', 순번: '2' }), item('c', { 상태: '취소' })];
    const views = selectDefault({ gantt: { filterField: '상태', filterValue: '진행', sortField: '순번', groupField: '상태' }, table: { order: ['c', 'a'] } }, 'gantt');
    expect([...viewGroups(rows, views.layoutConfig)]).toEqual([['진행 중', [rows[1], rows[0]]]]);
    expect(viewGroups(rows, views.views.table!).get('')).toEqual([rows[2], rows[0], rows[1]]);
  });
  it('AI 구성안에서 일정 필드와 색상을 검증한다', () => {
    const proposal = (config: LayoutConfig) => readProposal(JSON.stringify({ summary: '일정', question: '',
      menu: { name: '일정', template: '', fields, icon: 'flag', layout: 'gantt', layoutConfig: config } }));
    expect(proposal({ colors: { 완료: '#007788' }, startField: '시작일' })?.menu?.layoutConfig?.colors?.완료).toBe('#007788');
    expect(proposal({ startField: '출발일' })).toBeUndefined();
    expect(proposal({ colors: { 완료: 'url(x)' } })).toBeUndefined();
  });
});
