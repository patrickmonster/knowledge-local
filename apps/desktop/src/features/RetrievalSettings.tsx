import { useCallback, useState } from 'react';
import { dispatch, errorMessage } from '../api';
import { ErrorText, Loading, useExternalChanges, useResource } from '../components/ui';
import { useRetrievalLanguage, type BenchmarkMetric } from './retrievalApi';

export function RetrievalSettings({ projectId, onEmbeddingChange }: { projectId: string; onEmbeddingChange: () => void }) {
  const l = useRetrievalLanguage();
  const [show, setShow] = useState(false);
  return <details className="retrieval-section" onToggle={(event) => setShow(event.currentTarget.open)}>
    <summary>{l('색인 및 검색 품질', 'Index and retrieval quality')}</summary>
    {show && <QualityPanel key={projectId} projectId={projectId} onEmbeddingChange={onEmbeddingChange} />}
  </details>;
}

function QualityPanel({ projectId, onEmbeddingChange }: { projectId: string; onEmbeddingChange: () => void }) {
  const l = useRetrievalLanguage();
  const [name, setName] = useState('');
  const [firstPass, setFirstPass] = useState<'keyword' | 'semantic' | 'hybrid'>('keyword');
  const [modes, setModes] = useState<typeof firstPass[]>(['keyword']);
  const [noSynonyms, setNoSynonyms] = useState(true);
  const [chunks, setChunks] = useState<number[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [message, setMessage] = useState('');
  const [runId, setRunId] = useState('');
  const [baselineId, setBaselineId] = useState('');
  const [speed, setSpeed] = useState(false);
  const [budget, setBudget] = useState(0);
  const [historyLimit, setHistoryLimit] = useState(20);
  const project = { project_id: projectId };
  const readDataset = useCallback(() => dispatch('retrieval_dataset', { project_id: projectId }), [projectId]);
  const readRuns = useCallback(() => dispatch('list_benchmark_runs', { project_id: projectId, limit: historyLimit }), [historyLimit, projectId]);
  const readMonitor = useCallback(() => dispatch('get_benchmark_monitor', { project_id: projectId }), [projectId]);
  const readThresholds = useCallback(() => dispatch('get_search_thresholds', { project_id: projectId }), [projectId]);
  const readEmbedding = useCallback(() => dispatch('get_embedding_status', { project_id: projectId }), [projectId]);
  const readRecommendation = useCallback(() => dispatch('recommend_retrieval_settings', {
    project_id: projectId, run_id: runId || undefined, priority: speed ? 'speed' : 'quality', max_p95_ms: budget,
  }), [budget, projectId, runId, speed]);
  const dataset = useResource(readDataset);
  const runs = useResource(readRuns);
  const monitor = useResource(readMonitor);
  const thresholds = useResource(readThresholds);
  const embedding = useResource(readEmbedding);
  const recommendation = useResource(readRecommendation);
  useExternalChanges(() => { dataset.refresh(); runs.refresh(); monitor.refresh(); recommendation.refresh(); });
  const run = runs.value?.find((entry) => entry.id === runId) ?? runs.value?.[0];
  const baseline = runs.value?.find((entry) => entry.id === baselineId);
  const monitorState = monitor.value?.transition === 'recovered' && monitor.value.state === 'healthy' ? 'recovered' : monitor.value?.state;
  const monitorLabels: Record<string, string> = {
    scheduled: l('예약됨', 'Scheduled'), healthy: l('정상', 'Healthy'), degraded: l('저하', 'Degraded'),
    failed: l('실행 실패', 'Failed'), recovered: l('정상 복귀', 'Recovered'),
  };
  const action = async (work: () => Promise<unknown>) => {
    setBusy(true);
    setError('');
    setMessage('');
    try { await work(); setMessage(l('완료', 'Completed')); }
    catch (reason) { setError(errorMessage(reason)); }
    finally { setBusy(false); }
  };
  const configurations = [
    ...modes.map((mode) => ({ mode })),
    ...(noSynonyms ? [{ mode: firstPass, no_synonyms: true }] : []),
    ...chunks.map((size) => ({ mode: firstPass, reranker: 'bm25' as const, chunk_size: size })),
  ];
  const compare = () => action(async () => {
    await dispatch('run_retrieval_benchmark', { ...project, name: name.trim() || l('검색 벤치마크', 'Retrieval benchmark'),
      configurations,
    });
    setRunId('');
    runs.refresh();
    recommendation.refresh();
  });
  return <div className="retrieval-panel">
    <h3>{l('임베딩 색인', 'Embedding index')}</h3>
    {embedding.value && <p>{embedding.value.ready ? l('모델 준비됨', 'Model ready') : l('모델 사용 불가', 'Model unavailable')}
      {embedding.value.indexed_chunks != null && <> · {embedding.value.indexed_chunks} {l('색인된 청크', 'indexed chunks')}</>}
      {!embedding.value.ready && <> · {embedding.value.message}</>}
      {embedding.value.retry_at != null && <> · {l('자동 재시도 예정', 'Automatic retry scheduled')} {new Date(embedding.value.retry_at * 1000).toLocaleTimeString()}</>}
      {embedding.value.retries_exhausted && <> · {l('자동 재시도 횟수 초과', 'Automatic retries exhausted')}</>}</p>}
    <div className="button-row">
      <button className="button secondary" disabled={busy} onClick={() => void action(async () => {
        try { await dispatch('retry_embeddings', project); } finally { embedding.refresh(); onEmbeddingChange(); }
      })}>{l('임베딩 재시도', 'Retry embeddings')}</button>
      <button className="button secondary" disabled={busy} onClick={() => void action(async () => {
        try { await dispatch('reindex_project_embeddings', project); } finally { embedding.refresh(); onEmbeddingChange(); }
      })}>{l('임베딩 다시 색인', 'Reindex embeddings')}</button>
    </div>
    {thresholds.value && <form className="retrieval-options" key={JSON.stringify(thresholds.value)} onSubmit={(event) => {
      event.preventDefault();
      const data = new FormData(event.currentTarget);
      void action(async () => {
        await dispatch('set_search_thresholds', { ...project, vector_p95_ms: Number(data.get('milliseconds')), scanned_chunks: Number(data.get('chunks')), min_score: Number(data.get('min_score')) });
        thresholds.refresh();
        onEmbeddingChange();
      });
    }}>
      <label>{l('벡터 p95 검토 기준 (ms)', 'Vector p95 review threshold (ms)')} <input name="milliseconds" type="number" min="0" max="60000" step="0.1" defaultValue={thresholds.value.vector_p95_ms} /></label>
      <label>{l('비교 청크 수 기준', 'Scanned chunk threshold')} <input name="chunks" type="number" min="0" max="10000000" defaultValue={thresholds.value.scanned_chunks} /></label>
      <label>{l('검색 점수 하한', 'Minimum search score')} <input name="min_score" type="number" min="0" max="2" step="any" defaultValue={thresholds.value.min_score ?? 0} /></label>
      <button className="button secondary" disabled={busy}>{l('기준 저장', 'Save thresholds')}</button>
    </form>}
    <h3>{l('검색 벤치마크', 'Retrieval benchmark')}</h3>
    <ErrorText error={error || dataset.error || runs.error || monitor.error || recommendation.error || thresholds.error || embedding.error} />
    {busy && <Loading />}
    {!!message && <p role="status">{message}</p>}
    <p>{l('평가 표본', 'Evaluation samples')} · {dataset.value?.length ?? 0}</p>
    {!dataset.loading && !!dataset.value?.length && <details><summary>{l('피드백 표본 확인', 'Review feedback samples')}</summary>
      <ol>{dataset.value.map((item) => <li key={item.id}>{item.id.startsWith('task:') ? l('작업 피드백', 'Task feedback') : l('검색 투표', 'Search vote')} · {item.query} · {item.relevant.length} {l('문서', 'documents')}</li>)}</ol>
    </details>}
    {!dataset.loading && !dataset.value?.length && <p>{l('검색어 기록을 켠 상태에서 작업을 시작하고, 사용한 맥락 문서를 피드백에 남긴 뒤 작업을 완료하세요. 문서 검색 결과에 도움이 됨을 표시해도 표본을 만들 수 있습니다.', 'With query logging enabled, start a task, record the context documents you used, and complete the task. Helpful votes on document search results also create samples.')}</p>}
    <div className="retrieval-options">
      <label>{l('실험 이름', 'Run name')} <input value={name} maxLength={100} onChange={(event) => setName(event.target.value)} /></label>
      <fieldset><legend>{l('비교할 검색 방식', 'Search modes to compare')}</legend>
        {(['keyword', 'semantic', 'hybrid'] as const).map((mode) => <label key={mode}>
          <input type="checkbox" checked={modes.includes(mode)} onChange={(event) =>
            setModes((current) => event.target.checked ? [...current, mode] : current.filter((item) => item !== mode))} />
          {{ keyword: l('키워드', 'Keyword'), semantic: l('의미', 'Semantic'), hybrid: l('하이브리드', 'Hybrid') }[mode]}
        </label>)}
      </fieldset>
      <label>{l('실험의 1차 검색', 'First-pass search for variants')} <select value={firstPass} onChange={(event) => setFirstPass(event.target.value as typeof firstPass)}>
        <option value="keyword">{l('키워드', 'Keyword')}</option><option value="semantic">{l('의미', 'Semantic')}</option><option value="hybrid">{l('하이브리드', 'Hybrid')}</option>
      </select></label>
      <label><input type="checkbox" checked={noSynonyms} onChange={(event) => setNoSynonyms(event.target.checked)} /> {l('동의어 제외 비교', 'Compare without synonyms')}</label>
      <fieldset><legend>{l('BM25 재정렬 청크 길이', 'BM25 reranking passage length')}</legend>
        {[800, 1600, 3200].map((size) => <label key={size}><input type="checkbox" checked={chunks.includes(size)}
          onChange={(event) => setChunks((items) => event.target.checked ? [...items, size] : items.filter((item) => item !== size))} /> {size}</label>)}
      </fieldset>
      {configurations.length > 6 && <p>{l('설정을 6개 이하로 선택하세요.', 'Select up to six configurations.')}</p>}
      <button className="button secondary" disabled={busy || !dataset.value?.length || configurations.length < 2 || configurations.length > 6}
        onClick={() => void compare()}>{l('비교 실행 및 저장', 'Run and save comparison')}</button>
    </div>
    {run && <>
      <h3>{l('실험 이력', 'Run history')}</h3>
      <label>{l('선택한 실험', 'Selected run')} <select value={run.id} onChange={(event) => setRunId(event.target.value)}>
        {runs.value?.map((entry) => <option key={entry.id} value={entry.id}>{entry.name} · {new Date(entry.created_at).toLocaleString()} ({entry.sample_count})</option>)}
      </select></label>
      <label>{l('비교 기준', 'Comparison baseline')} <select value={baselineId} onChange={(event) => setBaselineId(event.target.value)}>
        <option value="">{l('선택 안 함', 'None')}</option>{runs.value?.map((entry) => <option key={entry.id} value={entry.id}>{entry.name} · {new Date(entry.created_at).toLocaleString()}</option>)}
      </select></label>
      {baseline && run.dataset_hash !== baseline.dataset_hash && <p>{l('서로 다른 평가 표본입니다.', 'Runs use different evaluation samples.')}</p>}
      {runs.value?.length === historyLimit && historyLimit < 100 && <button className="text-button" onClick={() => setHistoryLimit((limit) => Math.min(100, limit + 20))}>{l('이전 실험 더 보기', 'Load earlier runs')}</button>}
      <Metrics rows={run.metrics} baseline={baseline?.dataset_hash === run.dataset_hash ? baseline.metrics : undefined} />
      <h3>{l('검색 설정 추천', 'Recommended settings')}</h3>
      <label><input type="checkbox" checked={speed} onChange={(event) => setSpeed(event.target.checked)} /> {l('속도 우선', 'Prioritize speed')}</label>
      <label>{l('최대 p95 (ms)', 'Maximum p95 (ms)')} <input type="number" min="0" value={budget} onChange={(event) => setBudget(Math.max(0, Number(event.target.value)))} /></label>
      {recommendation.value?.status === 'no_eligible' && <p>{l('조건에 맞는 설정이 없습니다.', 'No configuration met the criteria.')}</p>}
      {!!recommendation.value?.options.length && <Metrics rows={recommendation.value.options} />}
      <h3>{l('자동 품질 평가', 'Scheduled quality checks')}</h3>
      {monitor.value && <p>{monitorLabels[monitorState ?? ''] ?? monitorState}
        {monitor.value.next_at && <> · {l('다음 실행', 'Next run')} {new Date(monitor.value.next_at * 1000).toLocaleString()}</>}</p>}
      <form className="retrieval-options" onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        void action(async () => {
          await dispatch('set_benchmark_monitor', { ...project, enabled: true, run_id: run.id,
            interval_hours: Number(data.get('hours')), quality_drop: Number(data.get('drop')) / 100,
            latency_increase: Number(data.get('latency')) / 100 });
          monitor.refresh();
        });
      }}>
        <label>{l('간격 (시간)', 'Interval (hours)')} <input name="hours" type="number" min="1" max="8760" defaultValue={monitor.value?.interval_hours ?? 24} required /></label>
        <label>{l('정확도 하락 (%p)', 'Quality drop (pp)')} <input name="drop" type="number" min="0.1" max="100" step="0.1" defaultValue="5" required /></label>
        <label>{l('시간 증가 (%)', 'Latency increase (%)')} <input name="latency" type="number" min="0.1" max="10000" step="0.1" defaultValue="25" required /></label>
        <button className="button secondary" disabled={busy}>{l('선택한 실험을 기준으로 예약', 'Schedule using selected run')}</button>
        <button type="button" className="button secondary" disabled={busy || !monitor.value} onClick={() => void action(async () => {
          await dispatch('set_benchmark_monitor', { ...project, enabled: false }); monitor.refresh();
        })}>{l('예약 해제', 'Disable schedule')}</button>
      </form>
    </>}
  </div>;
}

function Metrics({ rows, baseline }: { rows: BenchmarkMetric[]; baseline?: BenchmarkMetric[] }) {
  const l = useRetrievalLanguage();
  const label = (row: BenchmarkMetric) => [
    row.mode === 'keyword' ? l('키워드', 'Keyword') : row.mode === 'semantic' ? l('의미', 'Semantic') : l('하이브리드', 'Hybrid'),
    row.no_synonyms && l('동의어 제외', 'No synonyms'), row.reranker && `BM25 · ${row.chunk_size}`,
  ].filter(Boolean).join(' · ');
  const keys = ['recall_at_5', 'mrr_at_5', 'mean_ms', 'p95_ms'] as const;
  return <div className="retrieval-table"><table>
    <thead><tr><th>{l('검색 설정', 'Configuration')}</th><th>Recall@5</th><th>MRR@5</th><th>{l('평균 (ms)', 'Mean (ms)')}</th><th>p95 (ms)</th></tr></thead>
    <tbody>{rows.map((row) => {
      const reference = baseline?.find((item) => label(item) === label(row));
      return <tr key={label(row)}><th scope="row">{label(row)} {row.recommended && <strong>· {l('추천', 'Recommended')}</strong>}</th>
        {keys.map((key) => <td key={key}>{row[key].toFixed(key.endsWith('_ms') ? 1 : 3)}
          {reference && <small> ({row[key] - reference[key] >= 0 ? '+' : ''}{(row[key] - reference[key]).toFixed(key.endsWith('_ms') ? 1 : 3)})</small>}</td>)}</tr>;
    })}</tbody>
  </table></div>;
}
