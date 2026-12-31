import { useCallback, useState } from 'react';
import { dispatch, errorMessage } from '../api';
import { ErrorText, Loading, Markdown, useResource } from '../components/ui';
import { useRetrievalLanguage, type ConceptRelation, type DocumentConcept, type DocumentConcepts } from './retrievalApi';

type EditorProps = { projectId: string; documentId: string; close: () => void; saved: () => void };

export function ConceptEditor(props: EditorProps) {
  const { projectId, documentId, close } = props;
  const l = useRetrievalLanguage();
  const read = useCallback(() => dispatch('get_document_concepts', { project_id: projectId, document_id: documentId }), [projectId, documentId]);
  const document = useResource(read);
  return <section className="retrieval-panel" aria-label={l('문서 개념 편집', 'Edit document concepts')}>
    <button type="button" className="text-button" onClick={close}>{l('편집 닫기', 'Close editor')}</button>
    {document.loading && <Loading />}
    <ErrorText error={document.error} onRetry={document.refresh} />
    {document.value && <ConceptForm key={document.value.revision} {...props} document={document.value} />}
  </section>;
}

function ConceptForm({ projectId, documentId, document, saved }: EditorProps & { document: DocumentConcepts }) {
  const l = useRetrievalLanguage();
  const [concepts, setConcepts] = useState(document.concepts);
  const [relations, setRelations] = useState(() => {
    const names = new Map(document.concepts.map((item) => [item.name.trim().toLowerCase(), item.name.trim()]));
    return document.relations.map((item) => ({
      ...item,
      source: names.get(item.source.trim().toLowerCase()) ?? item.source,
      target: names.get(item.target.trim().toLowerCase()) ?? item.target,
    }));
  });
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const changeConcept = (index: number, patch: Partial<DocumentConcept>) =>
    setConcepts((items) => items.map((item, i) => i === index ? { ...item, ...patch } : item));
  const changeRelation = (index: number, patch: Partial<ConceptRelation>) =>
    setRelations((items) => items.map((item, i) => i === index ? { ...item, ...patch } : item));
  const save = async () => {
    setPending(true);
    setError('');
    try {
      await dispatch('save_document_concepts', {
        project_id: projectId, document_id: documentId, revision: document.revision, concepts, relations,
      });
      saved();
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      setPending(false);
    }
  };
  const names = [...new Set(concepts.map((item) => item.name.trim()).filter(Boolean))];
  return <>
    <h3>{document.title}</h3>
    {document.extracted_revision != null && document.extracted_revision !== document.revision &&
      <p>{l('문서가 바뀌었습니다. 현재 원문과 근거를 대조한 뒤 저장하세요.', 'The document changed. Review the current text and evidence before saving.')}</p>}
    <details><summary>{l('현재 문서 원문', 'Current document')}</summary><Markdown body={document.body} /></details>
    {document.status === 'active' && <form onSubmit={(event) => { event.preventDefault(); void save(); }}>
      <fieldset disabled={pending}>
        <legend>{l('개념과 근거', 'Concepts and evidence')}</legend>
        {concepts.map((concept, index) => <div key={index} className="retrieval-options">
          <label>{l('개념 이름', 'Concept name')} <input required maxLength={120} value={concept.name} onChange={(event) => {
            const name = event.target.value;
            changeConcept(index, { name });
            const previous = concept.name.trim().toLowerCase();
            if (previous) setRelations((items) => items.map((item) => ({
              ...item,
              source: item.source.trim().toLowerCase() === previous ? name.trim() : item.source,
              target: item.target.trim().toLowerCase() === previous ? name.trim() : item.target,
            })));
          }} /></label>
          <label>{l('설명', 'Description')} <input maxLength={500} value={concept.description ?? ''} onChange={(event) => changeConcept(index, { description: event.target.value })} /></label>
          <label>{l('근거', 'Evidence')} <textarea maxLength={300} value={concept.evidence ?? ''} onChange={(event) => changeConcept(index, { evidence: event.target.value })} /></label>
          <button type="button" className="text-button" onClick={() => {
            const name = concept.name.trim().toLowerCase();
            setConcepts((items) => items.filter((_, i) => i !== index));
            setRelations((items) => items.filter((item) => ![item.source, item.target].some((end) => end.trim().toLowerCase() === name)));
          }}>{l('개념 삭제', 'Remove concept')}</button>
        </div>)}
        <button type="button" className="text-button" disabled={concepts.length >= 50} onClick={() => setConcepts((items) => [...items, { name: '' }])}>{l('개념 추가', 'Add concept')}</button>
      </fieldset>
      <fieldset disabled={pending}>
        <legend>{l('개념 간 관계', 'Concept relationships')}</legend>
        {relations.map((relation, index) => <div key={index} className="retrieval-options">
          {(['source', 'target'] as const).map((end) => <label key={end}>{end === 'source' ? l('시작 개념', 'Source concept') : l('대상 개념', 'Target concept')}
            <select required value={relation[end]} onChange={(event) => changeRelation(index, { [end]: event.target.value })}>
              <option value="">{l('개념 선택', 'Select concept')}</option>
              {names.map((name) => <option key={name} value={name}>{name}</option>)}
            </select>
          </label>)}
          <label>{l('관계 이름', 'Relationship name')} <input required maxLength={40} value={relation.relation} onChange={(event) => changeRelation(index, { relation: event.target.value })} /></label>
          <label>{l('관계 근거', 'Relationship evidence')} <textarea maxLength={300} value={relation.evidence ?? ''} onChange={(event) => changeRelation(index, { evidence: event.target.value })} /></label>
          <button type="button" className="text-button" onClick={() => setRelations((items) => items.filter((_, i) => i !== index))}>{l('관계 삭제', 'Remove relationship')}</button>
        </div>)}
        <button type="button" className="text-button" disabled={!names.length || relations.length >= 100} onClick={() => setRelations((items) => [...items, { source: '', target: '', relation: '' }])}>{l('관계 추가', 'Add relationship')}</button>
      </fieldset>
      <ErrorText error={error} />
      <button className="button secondary" disabled={pending}>{l('개념과 근거 저장', 'Save concepts and evidence')}</button>
    </form>}
  </>;
}
