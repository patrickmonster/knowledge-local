import { useCallback, useMemo, useState } from 'react';
import { dispatch } from '../api';
import { ErrorText, Loading, useExternalChanges, usePages } from '../components/ui';
import { exploreSchema } from './ddlModel';
import { useKnowledgeLanguage } from './knowledgeLanguage';

export function DdlExplorer({ projectId, open }: { projectId: string; open: (id: string) => void }) {
  const text = useKnowledgeLanguage();
  const [status, setStatus] = useState('active');
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState('');
  const read = useCallback((offset: number, limit: number) => dispatch('list_documents', { project_id: projectId, status, offset, limit }), [projectId, status]);
  const docs = usePages(read, 1000);
  useExternalChanges(docs.refresh);
  const tables = useMemo(() => exploreSchema(docs.value ?? []), [docs.value]);
  const needle = query.trim().toLowerCase();
  const shown = tables.filter((table) => [table.name, table.description, ...table.columns.flatMap((column) =>
    [column.name, column.type, column.description])].some((item) => item.toLowerCase().includes(needle)));
  const table = shown.find((item) => item.name === selected) ?? shown[0];
  return <>
    <div className="knowledge-actions">
      <input aria-label={text('Search tables and columns', '테이블과 컬럼 검색')} placeholder={text('Search tables and columns', '테이블과 컬럼 검색')} value={query} onChange={(event) => setQuery(event.target.value)} />
      <select aria-label={text('Document status', '문서 상태')} value={status} onChange={(event) => setStatus(event.target.value)}>
        <option value="active">{text('Active', '확정')}</option><option value="draft">{text('Draft', '검토 대기')}</option><option value="archived">{text('Archived', '보관')}</option>
      </select>
    </div>
    <ErrorText error={docs.error} onRetry={docs.refresh} />
    {docs.loading && <Loading />}
    {docs.more && <button className="text-button" disabled={docs.loading} onClick={() => void docs.loadMore()}>{text('Scan more documents', '문서 더 탐색')}</button>}
    {!docs.loading && !docs.error && !shown.length && <p>{text('No tables found', '테이블을 찾을 수 없습니다')}</p>}
    <div className="knowledge-library-grid">
      <div>{shown.map((item) => <button className="record-row" key={item.name} aria-current={item === table} onClick={() => setSelected(item.name)}>{item.name}</button>)}</div>
      {table && <div>
        <h3>{table.name}</h3>
        {table.description && <p>{table.description}</p>}
        <table className="knowledge-schema">
          <thead><tr>{[text('Column', '컬럼'), text('Type', '형식'), text('Constraints and description', '제약 및 설명'), text('Source', '출처')].map((label) => <th key={label}>{label}</th>)}</tr></thead>
          <tbody>{table.columns.map((column, index) => <tr key={index}><td>{column.name}</td><td>{column.type}</td><td>{column.constraints}{column.description && <div>{column.description}</div>}</td>
            <td><button className="text-button" onClick={() => open(column.source.id)}>{column.source.title}</button></td></tr>)}</tbody>
        </table>
        {[[text('Constraints', '제약'), table.constraints], [text('Indexes', '인덱스'), table.indexes],
          [text('References', '참조'), table.references], [text('Referenced by', '이 테이블을 참조'), tables.filter((item) => item.references.includes(table.name)).map((item) => item.name)]
        ].map(([label, values]) => Array.isArray(values) && values.length > 0 && <div key={String(label)}><h4>{label}</h4><ul>{[...new Set(values)].map((item) => <li key={item}>{item}</li>)}</ul></div>)}
        <h4>{text('Source documents', '출처 문서')}</h4>
        {table.sources.map((source) => <div key={source.id}><button className="text-button" onClick={() => open(source.id)}>{source.title}</button></div>)}
        {table.sql.length > 0 && <details className="knowledge-panel"><summary>SQL</summary><pre>{table.sql.join('\n\n')}</pre></details>}
      </div>}
    </div>
  </>;
}
