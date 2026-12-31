import { useState } from 'react';
import { FileUp } from 'lucide-react';
import { dispatch, errorMessage, type AiExcerpt } from '../api';
import { ErrorText, Modal, useActions } from '../components/ui';
import { useLanguage } from '../i18n';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import { notifyLibraryEntrySaved } from './RequestSuggestions';
import { isSkillFile, skillHeader, skillTitle } from './skillFile';

export function SkillImport({ projectId, projectName, files, close, saved, send }: {
  projectId: string; projectName?: string; files: AiExcerpt[]; close: () => void;
  saved: (file: AiExcerpt) => void; send?: () => void;
}) {
  const { t, known } = useLanguage();
  const text = useKnowledgeLanguage();
  const { notice, confirm } = useActions();
  const [index, setIndex] = useState(0);
  const file = files[index];
  const [title, setTitle] = useState(() => skillTitle(file));
  const [body, setBody] = useState(file.text);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const leave = async (action: () => void) => {
    if (pending) return;
    if ((title !== skillTitle(file) || body !== file.text) &&
      !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    action();
  };
  const save = async () => {
    if (pending || !title.trim() || !body.trim()) return;
    setPending(true);
    setError('');
    try {
      const { description, trigger } = skillHeader(body);
      const entry = await dispatch('save_entry', {
        project_id: projectId, kind: 'skill', status: 'active', title: title.trim(), body,
        metadata: { description, trigger }, require_unique_title: true,
      });
      notifyLibraryEntrySaved(entry);
      notice(text(`Added “${entry.title}” to Library → Skills.`, `라이브러리 → 스킬에 ‘${entry.title}’을 추가했습니다.`));
      saved(file);
    } catch (reason) { setError(known(errorMessage(reason))); setPending(false); }
  };
  return <Modal className="skill-import" title={t('addLibrarySkill')} onClose={() => void leave(close)}>
    {projectName && <strong>{projectName} · {t('library')} → {t('skill')}</strong>}
    {files.length > 1 ? <label className="field"><span>{text('Skill file', '스킬 파일')}</span>
      <select disabled={pending} value={index} onChange={event => {
        const next = Number(event.target.value);
        void leave(() => { setIndex(next); setTitle(skillTitle(files[next])); setBody(files[next].text); setError(''); });
      }}>{files.map((item, i) => <option key={i} value={i}>{item.title}</option>)}</select>
    </label> : <p className="config-hint">{file.title}</p>}
    <label className="field"><span>{text('Title', '제목')}</span>
      <input value={title} disabled={pending} onChange={event => setTitle(event.target.value)} /></label>
    <label className="field"><span>{text('Instructions', '지침')}</span>
      <textarea rows={10} value={body} disabled={pending} onChange={event => setBody(event.target.value)} /></label>
    <p className="config-hint">{text(
      'Saving activates these instructions for project AI and MCP clients. Review them first. Only this Markdown is saved. Other files and scripts are excluded.',
      '저장하면 이 프로젝트의 AI와 MCP에서 사용할 수 있습니다. 지침을 확인해 주세요. 선택한 문서만 저장하며 다른 파일과 스크립트는 가져오지 않습니다.')}</p>
    <ErrorText error={error} />
    <div className="modal-actions">
      <button className="button secondary" disabled={pending} onClick={() => void leave(close)}>{t('cancel')}</button>
      {send && <button className="button secondary" disabled={pending} onClick={() => void leave(send)}>{text('Send to chat only', '채팅으로만 보내기')}</button>}
      <button className="button primary" disabled={pending || !title.trim() || !body.trim()} onClick={() => void save()}>
        {text('Save and activate', '스킬로 저장')}</button>
    </div>
  </Modal>;
}

export function ImportSkillButton({ projectId }: { projectId: string }) {
  const text = useKnowledgeLanguage();
  const { notice } = useActions();
  const [files, setFiles] = useState<AiExcerpt[]>([]);
  const [picking, setPicking] = useState(false);
  const pick = async () => {
    setPicking(true);
    try {
      const picked = await dispatch('ai_attach_file', {});
      if (!picked?.length) return;
      const candidates = picked.flatMap(item => 'error' in item || item.binary_base64 || item.image_base64
        ? [] : [{ title: item.title, text: item.text, file: true }]).filter(isSkillFile);
      if (!candidates.length) {
        const failure = picked.find(item => 'error' in item);
        notice(failure?.error ?? text('Choose a SKILL.md or an archive containing one.', 'SKILL.md 또는 이 파일이 들어 있는 ZIP이나 .skill 파일을 선택해 주세요.'), true);
      } else setFiles(candidates);
    } catch (reason) { notice(errorMessage(reason), true); }
    finally { setPicking(false); }
  };
  const close = () => setFiles([]);
  return <>
    <button className="button secondary compact" disabled={picking} onClick={() => void pick()}>
      <FileUp size={15} />{text('Import skill from file', '파일에서 스킬 가져오기')}</button>
    {files.length > 0 && <SkillImport projectId={projectId} files={files} close={close} saved={close} />}
  </>;
}
