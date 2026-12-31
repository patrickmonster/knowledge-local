import type { KnowledgeDocument as DocumentRecord } from '../api';

type KnowledgeProjectArg = { project_id: string };
type KnowledgeRecordArg = KnowledgeProjectArg & { id: string; revision?: number };
export type Relation = 'related' | 'supersedes' | 'implements' | 'cites';
export type DocumentRelation = { source_id: string; target_id: string; relation: Relation; source_title: string; target_title: string };
export type DocumentTemplate = { kind: string; sections: string[]; body: string };
export type DecisionSuggestion = { id: string; title: string; score: number; kind: 'entry' | 'document'; reason: 'similar' | 'possible_conflict' };
export type Recheck = {
  assignment: { assignee: string; interval_days: number; next_due: string } | null;
  history: { revision: number; assignee: string; note: string; confirmed_at: string }[];
};
export type Due = { id: string; title: string; assignee: string; next_due: string };
export type Review = { revision: number; outcome: 'approve' | 'reject'; reason: string; reviewed_at: string };
export type AttachmentOwner = KnowledgeProjectArg & { owner_id: string; owner_kind: 'document' | 'issue' };
export type Attachment = { id: string; name: string; mime: string; size: number; has_text: boolean };
export type AttachmentData = { id: string; name: string; mime: string; data_base64: string; extracted_text: string | null };
export type PromptArgument = { name: string; description: string; required: boolean };
export type PromptSummary = { id: string; name: string; title: string; triggers: string[]; arguments: PromptArgument[] };
type PromptResult = { matched: true; prompt: PromptSummary; instructions: string; missing_arguments: string[] }
  | { matched: false; candidates?: PromptSummary[] };

declare module '../api' {
  interface Operations {
    get_document_templates: [KnowledgeProjectArg, DocumentTemplate[]];
    create_templated_document: [Operations['save_document'][0], DocumentRecord];
    review_document: [KnowledgeRecordArg & { outcome: Review['outcome']; reason: string }, DocumentRecord];
    count_pending_reviews: [KnowledgeProjectArg, number];
    attachment_storage: [KnowledgeProjectArg, { count: number; bytes: number }];
    get_document_reviews: [KnowledgeRecordArg, Review[]];
    get_recheck: [KnowledgeRecordArg, Recheck];
    assign_recheck_owner: [KnowledgeRecordArg & { assignee?: string; interval_days?: number; remove?: boolean }, Recheck];
    confirm_recheck: [KnowledgeRecordArg & { note?: string }, Recheck];
    list_due_rechecks: [KnowledgeProjectArg, Due[]];
    save_wiki_section: [KnowledgeRecordArg & { start: number; end: number; original: string; replacement: string; reason: string }, DocumentRecord];
    list_attachments: [AttachmentOwner, Attachment[]];
    upload_attachment: [AttachmentOwner & { name: string; data_base64: string }, Attachment];
    download_attachment: [AttachmentOwner & { id: string }, AttachmentData];
    delete_attachment: [AttachmentOwner & { id: string }, unknown];
    reextract_attachment: [AttachmentOwner & { id: string }, { extracted_text: string | null }];
    get_design_css: [KnowledgeProjectArg & { name: string }, string | null];
    list_callable_triggers: [KnowledgeProjectArg, PromptSummary[]];
    get_task_prompt: [KnowledgeProjectArg & { id?: string; name?: string; request?: string; arguments?: Record<string, string> }, PromptResult];
    copy_rules: [KnowledgeProjectArg & { target_project_id: string; ids?: string[]; category?: string }, { copied: import('../api').Entry[] }];
  }
}
