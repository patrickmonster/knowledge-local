import { useCallback, useEffect, useState } from 'react';
import { dispatch, errorMessage, type KnowledgeDocument } from '../api';
import { ErrorText, Loading, Modal, useActions, useExternalChanges, usePages, useResource } from '../components/ui';
import { DdlExplorer } from './DdlExplorer';
import { DesignMarkdown } from './DesignPreview';
import { useKnowledgeLanguage } from './knowledgeLanguage';
import type { Review } from './knowledgeApi';

export function KnowledgeDesk({ projectId, screen, close, open, onReview }: {
  projectId: string; screen: 'review' | 'ddl' | 'due'; close: () => void; open: (id: string) => void; onReview: () => void;
}) {
  const text = useKnowledgeLanguage();
  const read = useCallback((offset: number, limit: number) => screen === 'review' ? dispatch('list_documents', { project_id: projectId, status: 'draft', offset, limit }) : Promise.resolve([]), [projectId, screen]);
  const dueRead = useCallback(() => dispatch('list_due_rechecks', { project_id: projectId }), [projectId]);
  const drafts = usePages(read);
  const due = useResource(dueRead, screen === 'due');
  const [selected, setSelected] = useState('');
  const [reason, setReason] = useState('');
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const draft = drafts.value?.find((doc) => doc.id === selected);
  useExternalChanges(() => { if (screen === 'review') drafts.refresh(); if (screen === 'due') due.refresh(); });
  const review = async (outcome: Review['outcome']) => {
    if (!draft || pending || !reason.trim()) return;
    setPending(true);
    setError('');
    try {
      await dispatch('review_document', { project_id: projectId, id: draft.id, revision: draft.revision, outcome, reason });
      setSelected('');
      setReason('');
      drafts.refresh();
      onReview();
    } catch (cause) { setError(errorMessage(cause)); } finally { setPending(false); }
  };
  const heading = screen === 'ddl' ? text('DDL explorer', 'DDL 탐색기') : screen === 'due' ? text('Due rechecks', '기한이 지난 재확인') : text('Review queue', '검토 대기');
  return <Modal title={heading} onClose={close} className="wide-modal">
    {screen === 'ddl' && <DdlExplorer projectId={projectId} open={open} />}
    {screen === 'due' && <>
      <ErrorText error={due.error} onRetry={due.refresh} />
      {due.loading && <Loading />}
      {due.value?.length === 0 && <p>{text('No rechecks are due.', '기한이 지난 문서가 없습니다.')}</p>}
      {due.value?.map((item) => <div className="knowledge-actions" key={item.id}>
        <button className="text-button" onClick={() => open(item.id)}>{item.title}</button><small>{item.assignee} · {item.next_due}</small>
      </div>)}
    </>}
    {screen === 'review' && <>
      <ErrorText error={error || drafts.error} onRetry={drafts.error ? drafts.refresh : undefined} />
      {drafts.loading && <Loading />}
      {!drafts.loading && drafts.value.length === 0 && <p>{text('No drafts awaiting review.', '검토할 초안이 없습니다.')}</p>}
      <div className="knowledge-library-grid">
        <div>{drafts.value?.map((doc) => <button className="record-row" key={doc.id} aria-current={doc === draft} disabled={pending}
          onClick={() => { setSelected(doc.id); setReason(''); setError(''); }}>{doc.title}</button>)}
          {drafts.more && <button className="text-button" disabled={drafts.loading || pending} onClick={() => void drafts.loadMore()}>{text('Load more', '더 보기')}</button>}</div>
        {draft && <div>
          <h3>{draft.title}</h3>
          <button className="text-button" onClick={() => open(draft.id)}>{text('Open document', '문서 열기')}</button>
          <DesignMarkdown body={draft.body} projectId={projectId} />
          <label className="field"><span>{text('Review reason', '검토 사유')}</span><textarea value={reason} onChange={(event) => setReason(event.target.value)} disabled={pending} /></label>
          <div className="knowledge-actions">
            <button className="button primary" disabled={pending || !reason.trim()} onClick={() => void review('approve')}>{text('Approve', '승인')}</button>
            <button className="button danger" disabled={pending || !reason.trim()} onClick={() => void review('reject')}>{text('Reject', '반려')}</button>
          </div>
        </div>}
      </div>
    </>}
  </Modal>;
}

export function RecheckPanel({ projectId, document }: { projectId: string; document: KnowledgeDocument }) {
  const text = useKnowledgeLanguage();
  const [visible, setVisible] = useState(false);
  const [assignee, setAssignee] = useState('');
  const [days, setDays] = useState('90');
  const [note, setNote] = useState('');
  const [pending, setPending] = useState(false);
  const [error, setError] = useState('');
  const id = document.id;
  const read = useCallback(() => dispatch('get_recheck', { project_id: projectId, id }), [projectId, id]);
  const schedule = useResource(read, visible);
  const reviewRead = useCallback(() => dispatch('get_document_reviews', { project_id: projectId, id }), [projectId, id]);
  const reviews = useResource(reviewRead);
  useExternalChanges(() => { schedule.refresh(); reviews.refresh(); });
  const assignment = schedule.value?.assignment;
  useEffect(() => {
    setAssignee(assignment?.assignee ?? '');
    setDays(String(assignment?.interval_days ?? 90));
  }, [assignment?.assignee, assignment?.interval_days]);
  const change = async (action: 'assign' | 'remove' | 'confirm') => {
    setPending(true);
    setError('');
    const args = { project_id: projectId, id, revision: document.revision };
    try {
      schedule.setValue(action === 'confirm' ? await dispatch('confirm_recheck', { ...args, note }) :
        await dispatch('assign_recheck_owner', { ...args, assignee, interval_days: Number(days), remove: action === 'remove' }));
      if (action === 'confirm') setNote('');
    } catch (cause) { setError(errorMessage(cause)); } finally { setPending(false); }
  };
  return <>
    {document.kind !== 'history' && <details className="knowledge-panel" onToggle={(event) => setVisible(event.currentTarget.open)}>
      <summary>{text('Document recheck', '문서 재확인')}{assignment && ` · ${assignment.assignee}`}</summary>
      <ErrorText error={error || schedule.error} onRetry={schedule.error ? schedule.refresh : undefined} />
      {assignment && <p>{text('Next due', '다음 확인 기한')} · {assignment.next_due} UTC</p>}
      <label className="field"><span>{text('Assignee label', '담당자 이름')}</span><input value={assignee} onChange={(event) => setAssignee(event.target.value)} /></label>
      <label className="field"><span>{text('Cadence in days', '확인 주기(일)')}</span><input type="number" min="1" max="3650" value={days} onChange={(event) => setDays(event.target.value)} /></label>
      <div className="knowledge-actions"><button className="button secondary compact" disabled={pending || !assignee.trim() || !Number.isInteger(Number(days)) || Number(days) < 1 || Number(days) > 3650}
        onClick={() => void change('assign')}>{text('Set schedule', '일정 저장')}</button>
        {assignment && <button className="text-button" disabled={pending} onClick={() => void change('remove')}>{text('Remove schedule', '일정 해제')}</button>}</div>
      {assignment && <><label className="field"><span>{text('Confirmation note', '확인 메모')}</span><input value={note} onChange={(event) => setNote(event.target.value)} /></label>
        <button className="button secondary compact" disabled={pending} onClick={() => void change('confirm')}>{text('Confirm current revision', '현재 버전 확인')}</button></>}
      {schedule.value?.history.map((item, index) => <p key={index}>{item.confirmed_at} · {item.assignee} · v{item.revision}{item.note && ` · ${item.note}`}</p>)}
    </details>}
    {reviews.value?.length ? <details className="knowledge-panel"><summary>{text('Review history', '검토 이력')}</summary>
      {reviews.value.map((item) => <p key={item.revision}>v{item.revision} · {item.outcome === 'approve' ? text('Approved', '승인') : text('Rejected', '반려')} · {item.reason}</p>)}
    </details> : null}
  </>;
}

export function wikiSections(body: string) {
  const starts = [{ start: 0, heading: '' }];
  let fence = '';
  for (const match of body.matchAll(/^(.*)$/gm)) {
    const line = match[1];
    const marker = /^ {0,3}(`{3,}|~{3,})/.exec(line)?.[1];
    if (marker) {
      if (!fence) fence = marker;
      else if (marker[0] === fence[0] && marker.length >= fence.length && /^ {0,3}[`~]+\s*$/.test(line)) fence = '';
      continue;
    }
    const title = /^ {0,3}(#{1,6})\s+(.+?)\s*#*\s*$/.exec(line);
    if (fence || !title) continue;
    starts.push({ start: match.index ?? 0, heading: title[2] });
  }
  return starts.map((section, index) => ({ ...section, end: starts[index + 1]?.start ?? body.length }))
    .filter((section) => section.start !== section.end);
}

export function WikiSections({ projectId, document, onSave, reload, onDirty }: {
  projectId: string; document: KnowledgeDocument; onSave: (doc: KnowledgeDocument) => void; reload: () => void; onDirty: (value: boolean) => void;
}) {
  const text = useKnowledgeLanguage();
  const { confirm } = useActions();
  const [selected, setSelected] = useState<number>();
  const [replacement, setReplacement] = useState('');
  const [reason, updateReason] = useState('');
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const sections = wikiSections(document.body);
  const encoder = new TextEncoder();
  const selectedSection = sections.find((section) => section.start === selected);
  const dirty = Boolean(selectedSection && replacement !== document.body.slice(selectedSection.start, selectedSection.end));
  useEffect(() => { onDirty(dirty); return () => onDirty(false); }, [dirty, onDirty]);
  return <>
    {sections.filter((section) => section.heading).length > 1 && <nav className="knowledge-panel" aria-label={text('Contents', '목차')}>
      {sections.map((section) => section.heading && <div key={section.start}><a href={`#wiki-${document.id}-${section.start}`}>{section.heading}</a></div>)}
    </nav>}
    {sections.map((section) => {
      const original = document.body.slice(section.start, section.end);
      const edit = selected === section.start;
      return <section key={section.start} id={`wiki-${document.id}-${section.start}`}>
        {edit ? <div className="knowledge-panel">
          <textarea className="markdown-input" aria-label={text('Section body', '절 본문')} value={replacement} disabled={pending} onChange={(event) => setReplacement(event.target.value)} />
          <label className="field"><span>{text('Reason for edit', '수정 사유')}</span><input value={reason} onChange={(event) => updateReason(event.target.value)} /></label>
          <ErrorText error={error} />
          <div className="knowledge-actions"><button className="button primary compact" disabled={pending || original === replacement} onClick={async () => {
            setPending(true);
            setError('');
            try {
              const updated = await dispatch('save_wiki_section', { project_id: projectId, id: document.id, revision: document.revision,
                start: encoder.encode(document.body.slice(0, section.start)).length, end: encoder.encode(document.body.slice(0, section.end)).length,
                original, replacement, reason: reason.trim() || `Edit section: ${section.heading || 'Introduction'}` });
              setSelected(undefined);
              onSave(updated);
            } catch (cause) { setError(errorMessage(cause)); } finally { setPending(false); }
          }}>{text('Save section', '절 저장')}</button>
            <button className="text-button" disabled={pending} onClick={() => setSelected(undefined)}>{text('Cancel', '취소')}</button>
            {error && <button className="text-button" onClick={() => { setSelected(undefined); reload(); }}>{text('Reload latest revision', '최신 버전 불러오기')}</button>}</div>
        </div> : <>
          <button className="text-button" disabled={pending} onClick={async () => {
            if (dirty && !await confirm({ title: text('Discard section changes?', '절 변경 사항을 취소할까요?'), action: text('Discard', '취소'), danger: true })) return;
            setSelected(section.start);
            setReplacement(original);
            updateReason('');
            setError('');
          }}>
            {text('Edit section', '절 편집')} · {section.heading || text('Introduction', '도입부')}</button>
          <DesignMarkdown body={original} projectId={projectId} />
        </>}
      </section>;
    })}
  </>;
}
