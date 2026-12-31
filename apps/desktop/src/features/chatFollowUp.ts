import type { AiTurn } from '../api';

const start = '<kl-next>';
const end = '</kl-next>';

// Only a separate final line can be a suggestion. A marker can straddle stream chunks.
export function splitReply(text: string, streaming = false): { answer: string; follow_up?: string } {
  const content = text.trimEnd();
  const offset = content.lastIndexOf('\n');
  if (offset < 0) return { answer: text };
  const tail = content.slice(offset + 1).trimStart();
  if (streaming && start.startsWith(tail)) return { answer: content.slice(0, offset).trimEnd() };
  if (!tail.startsWith(start) || (!streaming && !tail.endsWith(end))) return { answer: text };
  const answer = content.slice(0, offset).trimEnd();
  if (!answer) return { answer: text };
  if (streaming) return { answer };
  const suggestion = tail.slice(start.length, -end.length).trim();
  if (!suggestion || suggestion.length > 160 || /[<>\p{Cc}\p{Bidi_Control}]/u.test(suggestion)) return { answer };
  return { answer, follow_up: suggestion };
}

// Old turns and providers that omitted the optional line need no extra AI request.
export function nextPrompt(turn: AiTurn | undefined, language: string): string {
  if (!turn) return '';
  if (turn.interruption) return language === 'ko'
    ? '이전 답변이 끊긴 부분부터 중복 없이 이어서 작성해 줘'
    : 'Continue where the previous reply stopped without repeating it.';
  if (turn.follow_up && turn.follow_up !== turn.question) return turn.follow_up;
  const context = turn.question + '\n' + turn.answer;
  const ko = language === 'ko';
  const options: [RegExp, string, string][] = [
    [/미검증|확인하지 못|중단했|버그|재현|unverified|untested|reproduce|\bbugs?\b/i,
      '아직 확인하지 못한 항목의 재현 절차와 예상 결과를 정리해 줘', 'List the steps and expected results for the cases still unverified.'],
    [/실패|오류|에러|예외|실행되지|error|exception|fail(?:ed|ure)?/i,
      '원인을 좁히려면 어떤 로그부터 확인해야 해?', 'Which logs should I check first to narrow down the cause?'],
    [/비교|장단점|대안|compare|trade-?off|alternatives/i,
      '각 방법의 장단점과 선택 기준을 표로 정리해 줘', 'Compare the options and decision criteria in a table.'],
    [/테스트|검증|검사|tests?\b|verification/i,
      '빠진 테스트 케이스와 경계 조건을 짚어 줘', 'Which test cases and edge conditions are missing?'],
    [/수정|변경|구현|계획|설계|implement|changes?|plan|design/i,
      '첫 단계에서 바꿀 부분과 검증 방법을 구체적으로 알려줘', 'Which changes should come first and how can I verify them?'],
    [/설명|예시|어떻게|explain|how (?:do|can|to)/i,
      '실제 예시를 하나 들어 단계별로 설명해 줘', 'Walk me through a concrete example.'],
  ];
  for (const [pattern, korean, english] of options) {
    const prompt = ko ? korean : english;
    if (pattern.test(context) && prompt !== turn.question) return prompt;
  }
  return '';
}
