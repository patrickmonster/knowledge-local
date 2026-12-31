import { describe, expect, it } from 'vitest';
import { isSkillFile, requestsSkillImport, skillHeader, skillTitle } from '../src/features/skillFile';

describe('project skill imports', () => {
  it('only offers actual text file attachments, including legacy Windows paths', () => {
    const item = { title: 'sample.skill · docs\\SKILL.md', text: 'Check this', file: true };
    expect(isSkillFile(item)).toBe(true);
    expect(skillTitle(item)).toBe('docs');
    expect(isSkillFile({ ...item, file: false })).toBeFalsy();
    expect(isSkillFile({ ...item, title: 'NOTSKILL.md' })).toBe(false);
    expect(isSkillFile({ ...item, text: '[Binary, 90 bytes]' })).toBe(false);
    expect(isSkillFile({ ...item, text: '[Image]' })).toBe(false);
    expect(isSkillFile({ ...item, text: '  ' })).toBe(false);
  });

  it('only reads simple display hints from the initial front matter', () => {
    const source = '\uFEFF---\r\nname: "bug-bash"\r\ndescription: QA\r\ntrigger: 점검\r\nenabled: false\r\nproject_id: foreign\r\n---\r\n# QA\ntrigger: other';
    expect(skillHeader(source)).toEqual({ name: 'bug-bash', description: 'QA', trigger: '점검' });
    expect(skillTitle({ title: 'folder/SKILL.md', text: source })).toBe('bug-bash');
    expect(skillHeader('name: ignored\n---\ntrigger: ignored')).toEqual({});
  });

  it('recognizes an explicit request and leaves discussion in chat', () => {
    expect(requestsSkillImport('이거 스킬로 적용해줘')).toBe(true);
    expect(requestsSkillImport('라이브러리에 스킬 추가해 주세요.')).toBe(true);
    expect(requestsSkillImport('Register this skill')).toBe(true);
    expect(requestsSkillImport('스킬로 적용하지 마')).toBe(false);
    expect(requestsSkillImport('스킬로 적용하면 어떻게 돼?')).toBe(false);
    expect(requestsSkillImport('Can you explain how to install this skill?')).toBe(false);
  });
});
