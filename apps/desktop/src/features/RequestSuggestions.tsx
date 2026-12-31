import { useCallback, useEffect, useState } from 'react';
import { Lightbulb, X } from 'lucide-react';
import { dispatch, errorMessage, type Entry } from '../api';
import { ErrorText, Modal, useActions, useExternalChanges, useResource } from '../components/ui';
import { useLanguage } from '../i18n';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import './requestSuggestions.css';

type Kind = 'skill' | 'rule';
type Suggestion = { id: string; ids: string[]; variants: string[]; kind: Kind; command: string; count: number };

declare module '../api' {
  interface Operations {
    recommend_entries: [{ project_id: string; chat_id?: string }, Suggestion[]];
  }
}

const savedEvent = 'knowledge:library-entry-saved';

export function notifyLibraryEntrySaved(entry: Entry) {
  window.dispatchEvent(new CustomEvent(savedEvent, { detail: entry }));
}
type Props = { projectId: string } & (
  | { chatId: string; kind?: never; entries?: never; added?: never }
  | { chatId?: never; kind: Kind; entries?: Entry[]; added: (entry: Entry) => void }
);

// Keep only project-specific digests for hidden requests, even when storage is unavailable.
const dismissed = new Set<string>();
function hidden(id: string) {
  if (dismissed.has(id)) return true;
  try { return localStorage.getItem('knowledge.skip.' + id) === '1'; } catch { return false; }
}

export function RequestSuggestions({ projectId, chatId, kind, entries, added }: Props) {
  const { active = true, notice } = useActions();
  const { t } = useLanguage();
  const text = useKnowledgeLanguage();
  const [selected, setSelected] = useState<Suggestion>();
  const read = useCallback(async () => {
    if (kind && !entries) return [];
    return dispatch('recommend_entries', { project_id: projectId, chat_id: chatId });
  }, [projectId, chatId, kind, entries]);
  const suggestions = useResource(read, active);
  const { refresh } = suggestions;
  useExternalChanges(refresh);
  useEffect(() => {
    const saved = (event: Event) => {
      const item = (event as CustomEvent<Entry>).detail;
      if (item.project_id === projectId && item.kind === kind) added?.(item);
    };
    window.addEventListener(savedEvent, saved);
    return () => window.removeEventListener(savedEvent, saved);
  }, [projectId, kind, added]);

  const hide = (suggestion: Suggestion) => {
    for (const id of suggestion.ids) {
      dismissed.add(id);
      try { localStorage.setItem('knowledge.skip.' + id, '1'); } catch { /* Session only. */ }
    }
    suggestions.setValue(current => current?.filter(item => item.id !== suggestion.id));
    setSelected(undefined);
  };
  const items = (suggestions.value ?? []).filter(item => (!kind || kind === item.kind) && !item.ids.some(hidden));
  const review = (item: Suggestion) => <div className="request-suggestion" key={item.id}>
    <button className="request-review" onClick={() => setSelected(item)} title={item.command}>
      <Lightbulb size={15} />
      <span><strong>{text(`Suggested ${t(item.kind).toLowerCase()} · requested ${item.count} times`,
        `${t(item.kind)} 추천 · ${item.count}회 요청`)}</strong>
        <span>{item.command}</span></span>
    </button>
    <button className="icon-button" aria-label={text('Hide suggestion', '추천 숨기기')} title={text('Hide suggestion', '추천 숨기기')}
      onClick={() => hide(item)}><X size={14} /></button>
  </div>;
  if (!active) return null;
  return <>
    {!suggestions.loading && !suggestions.error && items.length > 0 && <div className="request-suggestions">
      {review(items[0])}
      {items.length > 1 && <details>
        <summary>{text(`Show ${items.length - 1} more`, `추천 ${items.length - 1}개 더 보기`)}</summary>
        {items.slice(1).map(review)}
      </details>}
    </div>}
    {selected && <Review projectId={projectId} item={selected} close={() => setSelected(undefined)} saved={entry => {
      hide(selected);
      notifyLibraryEntrySaved(entry);
      notice(text(`Saved to ${t(entry.kind)}`, `${t(entry.kind)}에 저장했습니다.`));
    }} />}
  </>;
}

function Review({ projectId, item, close, saved }: {
  projectId: string; item: Suggestion; close: () => void; saved: (entry: Entry) => void;
}) {
  const text = useKnowledgeLanguage();
  const { t } = useLanguage();
  const { confirm } = useActions();
  const [kind, setKind] = useState(item.kind);
  const defaultTitle = Array.from(item.command.replace(/[.!?。！？]+$/, '')).slice(0, 60).join('');
  const [title, setTitle] = useState(defaultTitle);
  const [body, setBody] = useState(item.command);
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const cancel = async () => {
    if (pending) return;
    if ((body !== item.command || title !== defaultTitle || kind !== item.kind) &&
      !await confirm({ title: t('dirty'), action: t('discard'), danger: true })) return;
    close();
  };
  const save = async () => {
    if (pending || !title.trim() || !body.trim()) return;
    setError('');
    setPending(true);
    try {
      const entry = await dispatch('save_entry', {
        project_id: projectId, kind, title: title.trim(), body: body.trim(), status: 'active',
        metadata: kind === 'rule' ? { category: 'work' } : {},
      });
      saved(entry);
    } catch (cause) { setError(errorMessage(cause)); setPending(false); }
  };
  return <Modal title={text('Review repeated request', '반복 요청 검토')} onClose={() => void cancel()}>
    <p className="config-hint">{text(`Found in ${item.count} of this project's last 200 chat requests. Checked locally.`,
      `이 프로젝트의 최근 채팅 요청 200개 중 ${item.count}회 반복됐어요. 기기 안에서만 분석했습니다.`)}</p>
    {item.variants.length > 0 && <div className="request-variants">
      <strong>{text('Other requests grouped with this one', '같은 뜻으로 묶은 다른 요청')}</strong>
      <ul>{item.variants.map(variant => <li key={variant}>{variant}</li>)}</ul>
    </div>}
    <label className="field"><span>{text('Save as', '저장 유형')}</span>
      <select value={kind} onChange={event => setKind(event.target.value as Kind)} disabled={pending}>
        <option value="skill">{t('skill')}</option><option value="rule">{t('rule')}</option>
      </select>
    </label>
    <p className="config-hint">{kind === 'skill'
      ? text('A skill guides similar tasks. Give it a descriptive title.', '비슷한 일을 요청할 때 참고합니다. 작업을 알아보기 쉬운 제목으로 적어 주세요.')
      : text('A rule applies across this project. Keep only standing instructions.', '이 프로젝트의 작업 전반에 적용합니다. 계속 지켜야 하는 지침만 남겨 주세요.')}</p>
    <label className="field"><span>{text('Title', '제목')}</span>
      <input value={title} disabled={pending} onChange={event => setTitle(event.target.value)} /></label>
    <label className="field"><span>{text('Instructions', '지침')}</span>
      <textarea rows={5} disabled={pending} value={body} onChange={event => setBody(event.target.value)} /></label>
    <p className="config-hint">{text('Saving activates these instructions for project AI and MCP clients. Remove private or one-time details.',
      '저장하면 프로젝트의 AI와 MCP 클라이언트가 이 지침을 사용할 수 있습니다. 개인정보와 일회성 정보는 지워 주세요.')}</p>
    <ErrorText error={error} />
    <div className="modal-actions">
      <button className="button secondary" disabled={pending} onClick={() => void cancel()}>{t('cancel')}</button>
      <button className="button primary" disabled={pending || !title.trim() || !body.trim()} onClick={() => void save()}>
        {text('Save and activate', kind === 'skill' ? '스킬로 저장' : '작업 규칙으로 저장')}</button>
    </div>
  </Modal>;
}
