import { createContext, useContext, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { AlertCircle, LoaderCircle, X, type LucideIcon } from 'lucide-react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { errorMessage } from '../api';
import { useLanguage } from '../i18n';

type ConfirmOptions = { title: string; description?: string; action: string; danger?: boolean };
export type WorkspaceActions = {
  active?: boolean;
  reportDocument?: (id?: string, title?: string) => void;
  confirm: (options: ConfirmOptions) => Promise<boolean>;
  notice: (message: string, error?: boolean) => void;
  registerDirty: (dirty: boolean) => void;
};
export const ActionsContext = createContext<WorkspaceActions>({
  confirm: async () => false,
  notice: () => undefined,
  registerDirty: () => undefined,
});

export function useActions() {
  return useContext(ActionsContext);
}

// 에이전트가 MCP로 데이터를 바꾼 횟수다.
export const ChangesContext = createContext(0);

export function useExternalChanges(refresh: () => void) {
  const changes = useContext(ChangesContext);
  const seen = useRef(changes);
  const latest = useRef(refresh);
  useEffect(() => { latest.current = refresh; });
  useEffect(() => {
    if (seen.current === changes) return;
    seen.current = changes;
    latest.current();
  }, [changes]);
}

export function useDirty(dirty: boolean) {
  const { registerDirty } = useActions();
  useEffect(() => {
    registerDirty(dirty);
    return () => registerDirty(false);
  }, [dirty, registerDirty]);
}

export function useWorkspaceKey(key: string, callback: () => void, enabled = true) {
  const { active = true } = useActions();
  const latest = useRef(callback);
  useEffect(() => { latest.current = callback; }, [callback]);
  useEffect(() => {
    if (!enabled || !active) return;
    const handler = (event: KeyboardEvent) => {
      if (event.isComposing || event.repeat || event.altKey || event.shiftKey) return;
      if ((!event.metaKey && !event.ctrlKey) || event.key.toLowerCase() !== key) return;
      if (document.querySelector('dialog[open]')) return;
      event.preventDefault();
      latest.current();
    };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [active, enabled, key]);
}

export function useResource<T>(read: () => Promise<T>, enabled = true) {
  const [value, setValue] = useState<T>();
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(enabled);
  const [generation, setGeneration] = useState(0);
  useEffect(() => {
    if (!enabled) return;
    let current = true;
    setLoading(true);
    setError('');
    read().then(
      (result) => { if (current) setValue(result); },
      (reason) => { if (current) setError(errorMessage(reason)); },
    ).finally(() => { if (current) setLoading(false); });
    return () => { current = false; };
  }, [read, enabled, generation]);
  return { value, setValue, error, loading, refresh: () => setGeneration((previous) => previous + 1) };
}

export function Empty({ icon: Icon, title, description, action, className = '' }: {
  icon: LucideIcon; title: string; description?: string; action?: ReactNode; className?: string;
}) {
  return <div className={`empty ${className}`}>
    <span className="empty-icon"><Icon size={23} strokeWidth={1.65} /></span>
    <h2>{title}</h2>
    {description && <p>{description}</p>}
    {action}
  </div>;
}

export function Loading() {
  const { t } = useLanguage();
  return <p className="inline-message" role="status"><LoaderCircle size={16} className="spin" />{t('loading')}</p>;
}

export function ErrorText({ error, onRetry }: { error: string; onRetry?: () => void }) {
  const { t } = useLanguage();
  if (!error) return null;
  return <div className="error-text" role="alert"><AlertCircle size={16} /><span>{error}</span>
    {onRetry && <button className="text-button" onClick={onRetry}>{t('retry')}</button>}
  </div>;
}

export function Modal({ title, onClose, children, className = '' }: {
  title: string; onClose: () => void; children: ReactNode; className?: string;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const { t } = useLanguage();
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);
  return <dialog ref={dialog} aria-label={title} className={`modal ${className}`}
    onCancel={(event) => { event.preventDefault(); onClose(); }}
    onClick={(event) => { if (event.target === event.currentTarget) onClose(); }}>
    <div className="modal-body">
      <header><h2>{title}</h2><button className="icon-button" onClick={onClose} aria-label={t('close')} title={t('close')}><X size={18} /></button></header>
      {children}
    </div>
  </dialog>;
}

export function Confirmation({ options, resolve }: { options: ConfirmOptions; resolve: (value: boolean) => void }) {
  const { t } = useLanguage();
  return <Modal title={options.title} onClose={() => resolve(false)}>
    {options.description && <p>{options.description}</p>}
    <div className="modal-actions">
      <button className="button secondary" onClick={() => resolve(false)}>{t('cancel')}</button>
      <button className={`button ${options.danger ? 'danger' : 'primary'}`} onClick={() => resolve(true)}>{options.action}</button>
    </div>
  </Modal>;
}

export function Filter({ value, onChange, label, icon: Icon }: {
  value: string; onChange: (value: string) => void; label: string; icon: LucideIcon;
}) {
  return <label className="filter"><Icon size={15} /><input value={value} onChange={(event) => onChange(event.target.value)}
    placeholder={label} aria-label={label} />{value && <button type="button" aria-label={label} className="icon-button small" onClick={() => onChange('')}><X size={13} /></button>}</label>;
}

export function Markdown({ body }: { body: string }) {
  const { t } = useLanguage();
  if (!body.trim()) return <p className="muted">{t('emptyBody')}</p>;
  return <div className="markdown">
    <ReactMarkdown remarkPlugins={[remarkGfm]} skipHtml components={{
      // 원격 이미지와 링크가 WebView 밖으로 요청을 보내지 않도록 텍스트로 표시한다.
      img: ({ alt }) => <span>{alt}</span>,
      a: ({ children }) => <span className="markdown-link">{children}</span>,
      table: ({ children }) => <div className="table-scroll"><table>{children}</table></div>,
    }}>{body}</ReactMarkdown>
  </div>;
}

export function SearchForm({ value, onChange, onSubmit, label, button, inputRef, icon: Icon }: {
  value: string; onChange: (value: string) => void; onSubmit: () => void; label: string; button: string;
  inputRef?: React.RefObject<HTMLInputElement | null>; icon: LucideIcon;
}) {
  const submit = (event: FormEvent) => { event.preventDefault(); onSubmit(); };
  return <form className="search-form" onSubmit={submit}><Icon size={20} />
    <input ref={inputRef} value={value} onChange={(event) => onChange(event.target.value)} aria-label={label} placeholder={label} />
    <button className="button primary" disabled={!value.trim()}>{button}</button>
  </form>;
}

type Page<T> = {
  read: (offset: number, limit: number) => Promise<T[]>;
  rows: T[];
  loading: boolean;
  more: boolean;
  offset: number;
  error: string;
};

export function usePages<T extends { id: string }>(read: Page<T>['read'], size = 100) {
  const [page, setPage] = useState<Page<T>>({ read, rows: [], loading: true, more: false, offset: 0, error: '' });
  const [generation, setGeneration] = useState(0);
  const current = useRef(0);
  useEffect(() => {
    const request = ++current.current;
    setPage({ read, rows: [], loading: true, more: false, offset: 0, error: '' });
    read(0, size).then(
      (rows) => { if (request === current.current) setPage({ read, rows, loading: false, more: rows.length >= size, offset: rows.length, error: '' }); },
      (error) => { if (request === current.current) setPage({ read, rows: [], loading: false, more: false, offset: 0, error: errorMessage(error) }); },
    );
    return () => { current.current += 1; };
  }, [generation, read, size]);

  const loadMore = async () => {
    if (page.read !== read || page.loading || !page.more) return;
    const request = ++current.current;
    setPage((value) => ({ ...value, loading: true }));
    try {
      const rows = await read(page.offset, size);
      if (request === current.current) {
        const unique = [...new Map([...page.rows, ...rows].map((row) => [row.id, row])).values()];
        setPage({ read, rows: unique, loading: false, more: rows.length >= size, offset: page.offset + rows.length, error: '' });
      }
    } catch (reason) {
      if (request === current.current) setPage((value) => ({ ...value, loading: false, error: errorMessage(reason) }));
    }
  };
  return {
    value: page.read === read ? page.rows : [],
    error: page.read === read ? page.error : '',
    loading: page.read !== read || page.loading,
    more: page.read === read && page.more,
    refresh: () => setGeneration((value) => value + 1),
    loadMore,
  };
}
