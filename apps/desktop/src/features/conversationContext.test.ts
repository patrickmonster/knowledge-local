import { expect, test } from 'vitest';
import { conversationContext } from './conversationContext';

test('short chats are intact and long chats retain early decisions and recent exchanges', () => {
  const first = { question: '처음 요청', answer: '결정 사항은 파란색', excerpts: [] };
  expect(conversationContext([first])).toEqual({ history: [first] });
  const turns = [first, ...Array.from({ length: 70 }, (_, i) => ({
    question: '요청 ' + i, answer: '본문'.repeat(900), excerpts: [{ title: 'a.ts', text: 'test' }],
  }))];
  const original = JSON.stringify(turns);
  const result = conversationContext(turns);
  expect(result.summary).toContain('파란색');
  expect(result.history.at(-1)?.question).toBe('요청 69');
  expect(result.summary!.length).toBeLessThanOrEqual(6000);
  expect(JSON.stringify(turns)).toEqual(original);
});

test('a single large turn cannot erase the whole conversation', () => {
  const context = conversationContext([{ question: '기준 유지', answer: 'abc'.repeat(6000) + '\n다음 단계는 배포', excerpts: [] }]);
  expect(context.summary).toContain('기준 유지');
  expect(context.summary).toContain('다음 단계는 배포');
});

test('continuing an interrupted document preserves its final lines without replaying tool data', () => {
  const turn = {
    question: '문서 작성', answer: '본문'.repeat(15000) + '\n## 9. 운영 점검 항목\n1. 기존 회원 승인 조건',
    excerpts: [{ title: '자료', text: '긴 첨부'.repeat(8000) }], interruption: 'timeout' as const,
    activities: [{ index: 0, tool: 'search_knowledge' as const, reason: 'model' as const, status: 'stopped' as const }],
  };
  const { history } = conversationContext([turn]);
  expect(history[0].answer.endsWith('1. 기존 회원 승인 조건')).toBe(true);
  expect(history[0].interruption).toBe('timeout');
  expect(history[0].activities).toBeUndefined();
  expect(JSON.stringify(history).length).toBeLessThanOrEqual(16000);
});
