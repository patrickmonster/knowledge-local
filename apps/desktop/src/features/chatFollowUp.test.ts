import { expect, test } from 'vitest';
import { nextPrompt, splitReply } from './chatFollowUp';
import { conversationContext } from './conversationContext';

test('a split suggestion stays out of streaming output, the answer and future prompts', () => {
  const text = '빌드에 실패했습니다.';
  const suggestion = 'Windows 실행 로그에서 어떤 부분을 확인할까?';
  const suffix = '<kl-next>' + suggestion + '</kl-next>';
  for (let i = 1; i <= suffix.length; i++) {
    expect(splitReply(text + '\r\n' + suffix.slice(0, i), true)).toEqual({ answer: text });
  }
  const result = splitReply(text + '\n\n' + suffix + '\n');
  expect(result).toEqual({ answer: text, follow_up: suggestion });
  const turn = { question: '빌드 상태 확인', excerpts: [], ...result };
  expect(nextPrompt(turn, 'ko')).toBe(suggestion);
  expect(JSON.stringify(conversationContext([turn]))).not.toContain(suggestion);
});

test('preserves ordinary responses, literal examples and incomplete model output', () => {
  for (const answer of ['답변', '답변\n<kl-next>태그', '~~~\n<kl-next>예시</kl-next>\n~~~', '<kl-next>예시</kl-next>']) {
    expect(splitReply(answer)).toEqual({ answer });
  }
  expect(splitReply('답변\n<kl-next>숨김\u202e입력</kl-next>')).toEqual({ answer: '답변' });
});

test('older chats provide a relevant local next step when available', () => {
  const turn = { question: '버그 분석 결과', answer: '실행과 검증을 중단했습니다.', excerpts: [] };
  expect(nextPrompt(turn, 'ko')).toContain('재현 절차');
  expect(nextPrompt(turn, 'en')).toContain('steps');
  expect(nextPrompt(undefined, 'ko')).toBe('');
  expect(nextPrompt({ ...turn, question: '고마워', answer: '네!' }, 'ko')).toBe('');
});
