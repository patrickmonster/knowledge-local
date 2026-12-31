import { useTabSession } from '../tabSession';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { dispatch } from '../api';
import { ErrorText, Loading, useResource } from '../components/ui';
import { useRetrievalLanguage } from './retrievalApi';

export function VectorMap({ projectId, openDocument }: { projectId: string; openDocument: (id: string) => void }) {
  const l = useRetrievalLanguage();
  const session = useTabSession();
  const saved = session?.snapshot.vector;
  const [dimensions, setDimensions] = useState(saved?.dimensions ?? 2);
  const [angle, setAngle] = useState(saved?.angle ?? 35);
  const [selection, setSelection] = useState(saved?.selection ?? '');
  useEffect(() => { session?.remember({ vector: { dimensions, angle, selection } }); }, [session, dimensions, angle, selection]);
  const read = useCallback(() => dispatch('vector_projection', { project_id: projectId, dimensions }), [dimensions, projectId]);
  const map = useResource(read);
  const readNeighbors = useCallback(() => dispatch('vector_neighbors', { project_id: projectId, id: selection, limit: 12 }), [projectId, selection]);
  const detail = useResource(readNeighbors, !!selection);
  const view = useMemo(() => {
    const radians = angle * Math.PI / 180;
    const cos = Math.cos(radians);
    const sin = Math.sin(radians);
    const points = (map.value?.points ?? []).map((point) => {
      const [a = 0, b = 0, c = 0] = point.coordinates;
      const x = dimensions === 3 ? a * cos + c * sin : a;
      const z = dimensions === 3 ? c * cos - a * sin : 0;
      return { point, x, y: dimensions === 3 ? b * 0.9 + z * 0.4 : b, z };
    });
    const bound = Math.max(0.00001, ...points.flatMap(({ x, y }) => [Math.abs(x), Math.abs(y)]));
    return points.sort((a, b) => a.z - b.z).map((point) => ({
      ...point, left: 50 + 45 * point.x / bound, top: 50 - 45 * point.y / bound,
    }));
  }, [angle, dimensions, map.value]);
  const chunk = detail.value?.chunk.id === selection ? detail.value.chunk : undefined;
  return <div className="retrieval-panel">
    <div className="button-row">
      {[2, 3].map((n) => <button key={n} className="button secondary" aria-pressed={n === dimensions} onClick={() => setDimensions(n)}>{n}D PCA</button>)}
      {dimensions === 3 && <label>{l('회전', 'Rotation')} <input type="range" min="-180" max="180" value={angle} onChange={(event) => setAngle(Number(event.target.value))} /></label>}
      <button className="text-button" onClick={map.refresh}>{l('새로 고침', 'Refresh')}</button>
    </div>
    <ErrorText error={map.error} onRetry={map.refresh} />
    {map.loading && <Loading />}
    {!map.loading && !view.length && <p>{l('색인된 벡터가 없습니다.', 'There are no indexed vectors.')}</p>}
    {view.length > 0 && <>
      <p>{view.length} / {map.value?.total} {l('청크', 'chunks')} · {l('설명 분산', 'Explained variance')} {map.value?.explained_variance.map((value, i) => `PC${i + 1} ${(value * 100).toFixed(1)}%`).join(' · ')}</p>
      <div className="retrieval-vector-layout">
        <div className="retrieval-vector-map" role="group" aria-label={l('벡터 투영', 'Vector projection')}>
          {view.map(({ point, left, top }) => <button key={point.id} aria-label={point.title} aria-pressed={selection === point.id}
            title={point.path ?? point.title} style={{ left: `${left}%`, top: `${top}%` }} onClick={() => setSelection(point.id)} />)}
          <span className="retrieval-axis-x">PC1</span><span className="retrieval-axis-y">{dimensions === 3 ? 'PC2 / PC3' : 'PC2'}</span>
        </div>
        <div>
          <label>{l('청크 선택', 'Select a chunk')} <select value={selection} onChange={(event) => setSelection(event.target.value)}>
            <option value="">{l('선택 안 함', 'None')}</option>
            {map.value?.points.map((point) => <option value={point.id} key={point.id}>{point.title}{point.line ? ` · ${point.line}` : ''}</option>)}
          </select></label>
          {detail.loading && selection && <Loading />}
          <ErrorText error={detail.error} onRetry={detail.refresh} />
          {chunk && <>
            <h3>{chunk.title}</h3>
            {chunk.path && <p className="code-path">{chunk.path}{chunk.line ? `:${chunk.line}` : ''}</p>}
            {chunk.document_id && <button className="text-button" onClick={() => openDocument(chunk.document_id!)}>{l('문서 열기', 'Open document')}</button>}
            <pre className="source-snippet">{chunk.body}</pre>
            <h3>{l('코사인 이웃', 'Cosine neighbors')}</h3>
            <ul>{detail.value?.neighbors.map((neighbor) => <li key={neighbor.id}>
              <button className="text-button" onClick={() => setSelection(neighbor.id)}>{neighbor.title}</button> · {neighbor.similarity.toFixed(3)}
            </li>)}</ul>
          </>}
        </div>
      </div>
    </>}
  </div>;
}
