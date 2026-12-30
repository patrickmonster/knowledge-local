import { useCallback, useState, type ReactNode } from 'react';
import { ClipboardCheck, RefreshCw } from 'lucide-react';
import { dispatch, type QualityDocument, type QualityReport as Report } from '../api';
import { ErrorText, Loading, Modal, useResource } from '../components/ui';
import { useLanguage } from '../i18n';

type OpenRecord = (id: string) => void;

export function QualityReportCard({ projectId, openDocument, openDecision }: {
  projectId: string; openDocument: OpenRecord; openDecision: OpenRecord;
}) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  return <section className="settings-card">
    <h2><ClipboardCheck size={17} />{t('qualityManagement')}</h2>
    <div className="setting-row wrap">
      <p>{t('qualityIntro')}</p>
      <button className="button secondary" onClick={() => setOpen(true)}>{t('qualityReport')}</button>
    </div>
    {open && <QualityReportDialog projectId={projectId} close={() => setOpen(false)} openDocument={openDocument} openDecision={openDecision} />}
  </section>;
}

function QualityReportDialog({ projectId, close, openDocument, openDecision }: {
  projectId: string; close: () => void; openDocument: OpenRecord; openDecision: OpenRecord;
}) {
  const { t } = useLanguage();
  const read = useCallback(() => dispatch('quality_report', { project_id: projectId }), [projectId]);
  const report = useResource(read);
  return <Modal title={t('qualityReport')} onClose={close} className="wide-modal">
    {report.loading && <Loading />}
    <ErrorText error={report.error} onRetry={report.refresh} />
    {report.value && <Findings report={report.value} openDocument={openDocument} openDecision={openDecision} />}
    <div className="modal-actions">
      <button className="button secondary" disabled={report.loading} onClick={report.refresh}><RefreshCw size={15} />{t('refresh')}</button>
    </div>
  </Modal>;
}

function Findings({ report, openDocument, openDecision }: { report: Report; openDocument: OpenRecord; openDecision: OpenRecord }) {
  const { t, known, date, language } = useLanguage();
  const number = new Intl.NumberFormat(language);
  const percent = new Intl.NumberFormat(language, { style: 'percent', maximumFractionDigits: 1 });
  const similar = report.similar_documents ?? [];
  const total = report.duplicate_documents.length + similar.length + report.stale_documents.length
    + report.broken_links.length + report.decision_conflicts.length;
  if (!total) return <p className="quality-clean"><ClipboardCheck size={18} />{t('qualityClean')}</p>;
  return <div className="quality-categories">
    <Category title={t('qualityDuplicates')} count={report.duplicate_documents.length}>
      {report.duplicate_documents.map((group, index) => <li key={group.documents.map((item) => item.id).join(':')}>
        <div className="finding-heading"><h3>{t('qualityGroup')} {number.format(index + 1)}</h3><span className="chip neutral">{number.format(group.count)}</span></div>
        <ul className="finding-records">{group.documents.map((document) => <li key={document.id}><RecordLink record={document} open={openDocument} /></li>)}</ul>
      </li>)}
    </Category>
    <Category title={t('qualitySimilar')} count={similar.length}>
      {similar.map((pair) => <li key={pair.documents.map((item) => item.id).join(':')}>
        <div className="finding-heading"><h3>{t('qualitySimilarity')} {percent.format(pair.score)}</h3></div>
        <ul className="finding-records">{pair.documents.map((document) => <li key={document.id}><RecordLink record={document} open={openDocument} /></li>)}</ul>
      </li>)}
    </Category>
    <Category title={t('qualityStale')} count={report.stale_documents.length}>
      {report.stale_documents.map((document) => <li key={document.id}>
        <RecordLink record={document} open={openDocument} />
        <p>{known(document.reason)}</p>
        <small>{document.review_at ? `${t('qualityReviewDate')} · ${document.review_at}` : `${t('qualityUpdatedDate')} · ${date(document.updated_at)}`}</small>
      </li>)}
    </Category>
    <Category title={t('qualityBroken')} count={report.broken_links.length}>
      {report.broken_links.map((link) => <li key={JSON.stringify([link.id, link.target, link.target_id, link.reason])}>
        <button className="text-button" onClick={() => openDocument(link.id)}>{link.title}</button>
        <p>{t('qualityTarget')} · {link.target}</p>
        <small>{known(link.reason)}</small>
      </li>)}
    </Category>
    <Category title={t('qualityConflicts')} count={report.decision_conflicts.length}>
      {report.decision_conflicts.map((group) => <li key={group.topic}>
        <div className="finding-heading"><h3>{group.topic}</h3><span className="chip neutral">{number.format(group.count)}</span></div>
        <ul className="finding-records">{group.decisions.map((decision) => <li key={decision.id}>
          <RecordLink record={decision} open={decision.kind === 'entry' ? openDecision : openDocument}
            label={t(decision.kind === 'entry' ? 'qualityDecisionEntry' : 'qualityDecisionDocument')} />
        </li>)}</ul>
      </li>)}
    </Category>
  </div>;
}

function Category({ title, count, children }: { title: string; count: number; children: ReactNode }) {
  const { t, language } = useLanguage();
  return <details className="quality-category">
    <summary>{title} <span className="chip neutral">{count.toLocaleString(language)}</span></summary>
    {count ? <ul className="finding-list">{children}</ul> : <p>{t('qualityCategoryEmpty')}</p>}
  </details>;
}

function RecordLink({ record, open, label }: { record: QualityDocument; open: OpenRecord; label?: string }) {
  const { t, language } = useLanguage();
  return <div className="finding-record">
    <button className="text-button" onClick={() => open(record.id)}>{record.title}</button>
    {label && <small>{label}</small>}
    <small>{t('revision')} {record.revision.toLocaleString(language)}</small>
  </div>;
}
