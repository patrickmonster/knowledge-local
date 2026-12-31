import type { AiExcerpt } from '../api';

export function isSkillFile(item: AiExcerpt) {
  return item.file && /(?:^| · |[/\\])SKILL\.md$/i.test(item.title) &&
    !/^(?:\[Binary, \d+ bytes\]|\[Image\])$/.test(item.text) && Boolean(item.text.trim());
}

// This only opens a local review. Questions about an attachment still go to chat.
export function requestsSkillImport(question: string) {
  return /스킬\s*(?:로|을|에)?\s*(?:추가|등록|저장|적용|설치)(?:\s*해\s*(?:줘요?|주세요|주십시오)?)?[.!。！]*$/u.test(question)
    || /^(?:please\s+)?(?:add|save|register|install|apply)\b.*\bskill(?:\s+to\s+(?:the\s+)?library)?[.!]*$/i.test(question);
}

// Only simple, top-level display fields are hints. Preserve the entire Markdown
// for review and never pass arbitrary front matter through as entry metadata.
export function skillHeader(source: string) {
  const header = /^\uFEFF?---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/.exec(source)?.[1] ?? '';
  const fields: { name?: string; description?: string; trigger?: string } = {};
  for (const line of header.split(/\r?\n/)) {
    const match = /^(name|description|trigger):[ \t]*(.+)$/.exec(line);
    if (!match) continue;
    const value = match[2].trim().replace(/^(["'])(.*)\1$/, '$2').trim();
    if (value && !/^[>|][+-]?$/.test(value)) fields[match[1] as keyof typeof fields] = value;
  }
  return fields;
}

export function skillTitle(file: AiExcerpt) {
  const path = file.title.split(' · ').at(-1)!.split(/[/\\]/);
  return skillHeader(file.text).name || path.at(-2) || /^#[ \t]+(.+)$/m.exec(file.text)?.[1].trim()
    || (file.title.includes(' · ') ? file.title.split(' · ').at(-2)!.replace(/\.(zip|skill)$/i, '') : '');
}
