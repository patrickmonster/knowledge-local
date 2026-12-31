import type { Graph, GraphNode, KnowledgeDocument as RetrievalDocument, SearchMode, SearchResult } from '../api';
import { useLanguage } from '../i18n';

export function useRetrievalLanguage() {
  const { language } = useLanguage();
  return (ko: string, en: string) => language === 'ko' ? ko : en;
}

type RetrievalProject = { project_id: string };
export type SearchOptions = { query: string; mode: SearchMode; no_synonyms?: boolean; graph?: boolean; min_score?: number };
export type RetrievalHit = SearchResult & {
  project_id: string; project_name?: string; revision?: number; graph_path?: string[]; graph_edges?: { kind: string }[]; field?: string; before?: string[]; after?: string[];
};
export type Diagnostics = { elapsed_ms: number; lexical_ms: number; embed_ms?: number; vector_ms?: number; scanned_chunks?: number | null; total_chunks?: number | null; unindexed_chunks?: number | null; min_score?: number; score_excluded?: number; code_index_error?: boolean; fallback?: string; vector_review: boolean };
export type RelatedGraph = { related: { id: string; title: string; via: { kind: string; name?: string; relation?: string; direction?: string; document_id?: string; evidence?: string; stale?: boolean }[] }[] };
type Report = {
  hits: RetrievalHit[]; requested_mode: string; actual_mode?: string; expanded_terms?: string[]; diagnostics?: Diagnostics;
  projects?: { project_id: string; project_name: string; actual_mode: string; diagnostics: Diagnostics; expanded_terms: string[]; graph?: RelatedGraph | null }[];
  graph?: RelatedGraph | null;
};
export type ConceptSource = { document_id: string; title: string; evidence?: string; stale: boolean };
export type RetrievalNode = GraphNode & { degree?: number; documents?: number; stale?: number; sources?: ConceptSource[]; description?: string };
export type RetrievalGraph = Graph & {
  nodes: RetrievalNode[]; isolated?: number; truncated?: boolean;
  stats?: { extracted: number; stale: number; pending: number };
  suggestions?: { source: string; target: string; similarity: number }[];
};
type Config = { mode: SearchMode; no_synonyms?: boolean; reranker?: 'bm25'; chunk_size?: number };
export type BenchmarkMetric = Config & { recall_at_5: number; mrr_at_5: number; mean_ms: number; p95_ms: number; recommended?: boolean };
type BenchmarkRun = { id: string; name: string; created_at: string; sample_count: number; metrics: BenchmarkMetric[]; dataset_hash: string };
export type DocumentConcept = { name: string; type?: string; description?: string; evidence?: string };
export type ConceptRelation = { source: string; target: string; relation: string; evidence?: string };
export type DocumentConcepts = {
  id: string; title: string; body: string; status: string; revision: number; extracted_revision: number | null;
  concepts: DocumentConcept[]; relations: ConceptRelation[];
};
type VectorPoint = RetrievalHit & { coordinates: number[] };
type Monitor = { state: string; transition?: string; next_at?: number; interval_hours?: number; baseline_id?: string; last_run_id?: string };
type Thresholds = { vector_p95_ms: number; scanned_chunks: number; min_score: number };

declare module '../api' {
  interface Operations {
    search_report: [RetrievalProject & SearchOptions, Report];
    search_across_projects: [SearchOptions & { project_ids: string[] }, Report];
    grep_documents: [RetrievalProject & { query: string; regex: boolean; case_sensitive: boolean; context: number }, RetrievalHit[]];
    get_document_graph: [RetrievalProject & { suggest?: boolean; isolated?: boolean; query?: string; center_id?: string; depth?: number; limit?: number }, RetrievalGraph];
    get_document_concepts: [RetrievalProject & { document_id: string }, DocumentConcepts];
    save_document_concepts: [RetrievalProject & { document_id: string; revision: number; concepts: DocumentConcept[]; relations: ConceptRelation[] }, unknown];
    get_concept_graph: [RetrievalProject & { concept_id?: string; document_id?: string; depth?: number; limit?: number }, RetrievalGraph];
    get_concept: [RetrievalProject & { concept_id: string }, RetrievalNode & { relations: { source: string; target: string; kind: string; sources: ConceptSource[] }[] }];
    list_concept_queue: [RetrievalProject, { id: string; title: string; revision: number; extracted_revision?: number }[]];
    vector_projection: [RetrievalProject & { dimensions: number }, { points: VectorPoint[]; total: number; explained_variance: number[] }];
    vector_neighbors: [RetrievalProject & { id: string; limit?: number }, { chunk: RetrievalHit; neighbors: (RetrievalHit & { similarity: number })[] }];
    get_search_thresholds: [RetrievalProject, Thresholds];
    set_search_thresholds: [RetrievalProject & Thresholds, Thresholds];
    retry_embeddings: [RetrievalProject, unknown];
    reindex_project_embeddings: [RetrievalProject, unknown];
    retrieval_dataset: [RetrievalProject, { id: string; query: string; relevant: { document_id: string; revision: number }[] }[]];
    run_retrieval_benchmark: [RetrievalProject & { name: string; configurations: Config[] }, BenchmarkRun];
    list_benchmark_runs: [RetrievalProject & { limit?: number; offset?: number }, BenchmarkRun[]];
    recommend_retrieval_settings: [RetrievalProject & { run_id?: string; priority?: string; max_p95_ms?: number }, { status: string; options: BenchmarkMetric[] }];
    get_benchmark_monitor: [RetrievalProject, Monitor | null];
    set_benchmark_monitor: [RetrievalProject & { enabled: boolean; run_id?: string; interval_hours?: number; quality_drop?: number; latency_increase?: number }, Monitor | null];
    inspect_retrieval_document: [RetrievalProject & { id: string }, RetrievalDocument];
    rate_retrieval_result: [RetrievalProject & { search_id: string; helpful: boolean; document_id?: string; revision?: number }, unknown];
  }
}
