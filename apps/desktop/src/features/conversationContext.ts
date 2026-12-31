import type { AiTurn } from '../api';

const recentBudget = 16_000;
const summaryBudget = 6_000;
const important = /결정|요청|제외|반드시|금지|조건|미완|다음|완료|보류|합의|\b(?:decision|must|never|exclude|todo|next|pending|constraint|agreed)\b/i;

function clip(value: string, limit: number) {
  if (value.length <= limit) return value;
  return Array.from(value.slice(0, limit + 1)).slice(0, limit - 1).join('') + '…';
}

function extract(turn: AiTurn, index: number) {
  const lines = turn.answer.split(/\n+|(?<=[.!?])\s+/u).map(line => line.trim()).filter(Boolean);
  const selected = new Set([lines[0], ...lines.filter(line => important.test(line)).slice(0, 3), lines.at(-1)]);
  const attachments = turn.excerpts.map(item => clip(item.title, 52)).join(', ');
  return [
    '#' + (index + 1) + ' Q: ' + clip(turn.question.replace(/\s+/g, ' '), 260),
    attachments && 'Files: ' + attachments,
    'A: ' + clip([...selected].filter(Boolean).map(line => clip(line!, 150)).join(' '), 420),
  ].filter(Boolean).join('\n');
}

// Keep the original turns in SQLite. Compress only the outgoing prompt, without an extra provider call.
export function conversationContext(turns: AiTurn[]): { history: AiTurn[]; summary?: string } {
  const history: AiTurn[] = [];
  let remaining = recentBudget;
  for (let index = turns.length - 1; index >= 0; index--) {
    // Activity details belong to the local UI, never replay them as chat instructions.
    const { question, excerpts, answer } = turns[index];
    const turn = { question, excerpts, answer };
    const size = JSON.stringify(turn).length + 1;
    if (size > remaining) break;
    history.unshift(turn);
    remaining -= size;
  }
  const older = turns.length - history.length;
  if (!older) return { history };
  const summaries = new Map<number, string>();
  let space = summaryBudget;
  const add = (i: number) => {
    if (space < 160 || summaries.has(i)) return;
    const value = clip(extract(turns[i], i), space - 2);
    summaries.set(i, value);
    space -= value.length + 2;
  };
  add(0);
  add(older - 1);
  for (let i = older - 2; i > 0 && space >= 160; i--) {
    if (important.test(turns[i].question)) add(i);
  }
  for (let i = older - 2; i > 0 && space >= 160; i--) add(i);
  const summary = [...summaries.keys()].sort((a, b) => a - b).map(i => summaries.get(i)).join('\n\n');
  return { history, summary };
}
