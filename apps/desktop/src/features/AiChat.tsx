import { useCallback, useEffect, useRef, useState } from 'react';
import { Bot, History, Paperclip, Plus, Search, Send, Settings2, Trash2, X } from 'lucide-react';
import { dispatch, errorMessage, type AiId, type Project, type AiExcerpt as Excerpt, type AiTurn as Turn, type ChatSummary, type SaveTurn } from '../api';
import { Empty, ErrorText, Loading, Markdown, Modal, SearchForm, useActions, useDirty, useResource } from '../components/ui';
import { useLanguage } from '../i18n';
import { providers, readProviders, usable } from './AiConnections';

function Attach({ project, add, close }: { project: Project; add: (excerpt: Excerpt) => void; close: () => void }) {
  const { t } = useLanguage();
  const [input, setInput] = useState('');
  const [query, setQuery] = useState('');
  const search = useCallback(() => dispatch('search', { project_id: project.id, query, mode: 'hybrid' }), [project.id, query]);
  const results = useResource(search, Boolean(query));
  return <Modal title={t('aiAttach')} className="ai-attach" onClose={close}>
    <p>{project.name} · {t('aiAttachHint')}</p>
    <SearchForm value={input} onChange={setInput} label={t('searchInput')} icon={Search} button={t('runSearch')}
      onSubmit={() => { if (input.trim() === query) results.refresh(); else setQuery(input.trim()); }} />
    {results.loading && <Loading />}
    <ErrorText error={results.error} onRetry={results.refresh} />
    {!results.loading && !results.error && results.value?.length === 0 && <p>{t('noResults')}</p>}
    {!results.loading && !results.error && results.value?.map((row, index) => {
      const title = (row.title || row.path || row.source?.path || row.id).slice(0, 200);
      const text = row.body.slice(0, 2000);
      return <button key={index} className="ai-excerpt" onClick={() => add({ title, text })}>
        <strong><Plus size={14} /> {title}</strong><span>{text}</span>
      </button>;
    })}
  </Modal>;
}

type HistoryData = { chats: ChatSummary[]; recent?: ChatSummary; turns: Turn[] };

function Conversation({ initial, project, available, settings }: {
  initial: HistoryData; project?: Project; available: AiId[]; settings: () => void;
}) {
  const { confirm, notice } = useActions();
  const { t, known, date } = useLanguage();
  const [chats, setChats] = useState(initial.chats);
  const [active, setActive] = useState(initial.recent);
  const [selected, setSelected] = useState<AiId>();
  const [showHistory, setShowHistory] = useState(false);
  const [pending, setPending] = useState<SaveTurn>();
  const [turns, setTurns] = useState(initial.turns);
  const provider = active?.provider ?? selected ?? available[0];
  const connected = available.includes(provider);
  const scope = active ? active.project_id : project?.id ?? null;
  const [input, setInput] = useState('');
  const [excerpts, setExcerpts] = useState<Excerpt[]>([]);
  const [attach, setAttach] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const request = useRef('');
  const latest = useRef<HTMLDivElement>(null);
  const dirty = Boolean(pending || input.trim() || excerpts.length);
  useDirty(busy || dirty);
  useEffect(() => () => {
    if (request.current) void dispatch('ai_cancel', { request: request.current }).catch(() => undefined);
  }, []);
  useEffect(() => { latest.current?.scrollIntoView({ block: 'start' }); }, [turns, busy]);

  const discard = () => !dirty || confirm({ title: t('dirty'), action: t('discard'), danger: true });
  const reset = (chat: ChatSummary | undefined, messages: Turn[], next?: AiId) => {
    setActive(chat);
    setSelected(next);
    setTurns(messages);
    setInput('');
    setExcerpts([]);
    setPending(undefined);
    setError('');
    setShowHistory(false);
  };
  const newChat = async (next?: AiId) => {
    if (!await discard()) return;
    if (connected && !dirty && turns.length && next !== provider && !await confirm({ title: t('aiSwitch'), action: t('aiNew') })) return;
    reset(undefined, [], next);
  };
  const open = async (chat: ChatSummary) => {
    if (chat.id === active?.id) { setShowHistory(false); return; }
    if (!await discard()) return;
    setBusy(true);
    try {
      reset(chat, await dispatch('get_ai_chat', chat));
    } catch (reason) { setShowHistory(false); notice(errorMessage(reason), true); }
    finally { setBusy(false); }
  };
  const remove = async (chat: ChatSummary) => {
    if (chat.id === active?.id && !await discard()) return;
    if (!await confirm({ title: t('aiDelete'), description: chat.title, action: t('delete'), danger: true })) return;
    setBusy(true);
    try {
      await dispatch('delete_ai_chat', chat);
      setChats((items) => items.filter((item) => item.id !== chat.id));
      if (chat.id === active?.id) reset(undefined, [], connected ? provider : available[0]);
    } catch (reason) { setShowHistory(false); notice(errorMessage(reason), true); }
    finally { setBusy(false); }
  };
  const save = async (turn: SaveTurn) => {
    setBusy(true);
    try {
      const saved = await dispatch('save_ai_turn', turn);
      setActive(saved);
      setChats((items) => [saved, ...items.filter((item) => item.id !== saved.id)]);
      setPending(undefined);
    } catch { setPending(turn); }
    finally { setBusy(false); }
  };

  const submit = async () => {
    if (busy || pending || !connected || request.current || !input.trim()) return;
    const question = input.trim();
    const history: Turn[] = [];
    for (const turn of turns.slice(-6).reverse()) {
      if (JSON.stringify([turn, ...history]).length > 16000) break;
      history.unshift(turn);
    }
    const prompt = JSON.stringify({ history, excerpts, question });
    request.current = crypto.randomUUID();
    setBusy(true);
    setError('');
    try {
      const answer = await dispatch('ai_ask', { provider, prompt, request: request.current });
      const turn = { question, excerpts, answer };
      setTurns([...turns, turn]);
      setInput('');
      setExcerpts([]);
      await save({ ...turn, request: request.current, id: active?.id ?? crypto.randomUUID(), provider, project_id: scope });
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      request.current = '';
      setBusy(false);
    }
  };
  return <>
    <header className="page-heading"><h1>{t('aiChat')}</h1>
      <div className="button-row">
        <button className="button secondary" disabled={busy} onClick={() => setShowHistory(true)}><History size={15} />{t('aiHistory')}</button>
        <button className="button secondary" disabled={busy || !available.length} onClick={() => void newChat(connected ? provider : available[0])}><Plus size={15} />{t('aiNew')}</button>
        {provider && <select disabled={busy} aria-label={t('aiProvider')} value={provider} onChange={(event) => void newChat(event.target.value as AiId)}>
          {!connected && <option disabled value={provider}>{providers[provider]}</option>}
          {available.map((id) => <option key={id} value={id}>{providers[id]}</option>)}
        </select>}
        <button className="button secondary" onClick={settings}><Settings2 size={15} />{t('aiConnections')}</button>
      </div>
    </header>
    {active && <div className="ai-title"><span>{active.title}</span><small>{scope ? project?.name : t('aiGeneral')}</small></div>}
    {showHistory && <Modal title={t('aiHistory')} onClose={() => setShowHistory(false)} className="ai-history">
      {!chats.length && <p>{t('aiEmptyHistory')}</p>}
      {chats.map((chat) => <div key={chat.id} className="setting-row">
        <button className="ai-record" aria-current={chat.id === active?.id} disabled={busy} onClick={() => void open(chat)}>
          <strong>{chat.title}</strong>
          <small>{providers[chat.provider]} · {chat.project_id ? project?.name : t('aiGeneral')} · {date(chat.updated_at)}</small>
        </button>
        <button className="icon-button" disabled={busy} aria-label={t('delete') + ' ' + chat.title} onClick={() => void remove(chat)}><Trash2 size={15} /></button>
      </div>)}
    </Modal>}
    <div className="ai-log" aria-live="polite">
      {!turns.length && !busy && <Empty icon={Bot} title={t('aiStart')} description={t(connected ? 'aiAbout' : 'aiNoProvider')} />}
      {turns.map((turn, index) => <div className="ai-turn" key={index} ref={!busy && index === turns.length - 1 ? latest : undefined}>
        <div className="ai-question"><strong>{t('aiYou')}</strong><p>{turn.question}</p>
          {turn.excerpts.map((item, i) => <details key={i}><summary>{item.title}</summary><p>{item.text}</p></details>)}
        </div>
        <strong className="ai-byline"><Bot size={16} />{providers[provider]}</strong>
        <Markdown body={turn.answer} />
      </div>)}
      {busy && <div ref={latest} className="ai-byline" role="status"><Bot size={16} />{t('aiThinking')}</div>}
    </div>
    <ErrorText error={known(error)} />
    {pending && <ErrorText error={t('aiSaveError')} onRetry={busy ? undefined : () => void save(pending)} />}
    {!connected && active && <p className="config-hint">{t('aiReadOnly')}</p>}
    {connected && !pending && <div className="ai-compose">
      {excerpts.length > 0 && <div className="button-row">{excerpts.map((item, i) =>
        <button key={i} className="chip" disabled={busy} onClick={() => setExcerpts(excerpts.filter((_, j) => i !== j))}
          aria-label={t('delete') + ' ' + item.title}>{item.title} <X size={13} /></button>)}</div>}
      <textarea aria-label={t('aiPrompt')} placeholder={t('aiPrompt')} rows={3} disabled={busy} maxLength={10000}
        value={input} onChange={(event) => setInput(event.target.value)} onKeyDown={(event) => {
          if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && !event.nativeEvent.isComposing) {
            event.preventDefault();
            void submit();
          }
        }} />
      <div className="ai-heading">
        <div className="button-row">
          {scope && project && <button className="button secondary compact" disabled={busy || excerpts.length >= 4} onClick={() => setAttach(true)}>
            <Paperclip size={14} />{t('aiAttach')}</button>}
        </div>
        {busy ? <button className="button secondary" onClick={() => void dispatch('ai_cancel', { request: request.current }).catch(() => setError('aiFailed'))}>{t('cancel')}</button>
          : <button className="button primary" disabled={!input.trim()} onClick={() => void submit()}><Send size={14} />{t('aiAsk')}</button>}
      </div>
    </div>}
    <p className="config-hint">{t('aiPrivacy')}</p>
    {attach && project && <Attach project={project} close={() => setAttach(false)}
      add={(item) => { setExcerpts([...excerpts, item]); setAttach(false); }} />}
  </>;
}

export function AiChat({ project, settings }: { project?: Project; settings: () => void }) {
  const status = useResource(readProviders);
  const readHistory = useCallback(async () => {
    const chats = await dispatch('list_ai_chats', { project_id: project?.id ?? null });
    const recent = chats[0];
    const turns = recent ? await dispatch('get_ai_chat', recent) : [];
    if (project?.id) chats.push(...await dispatch('list_ai_chats', { project_id: null }));
    return { chats, recent, turns };
  }, [project?.id]);
  const records = useResource(readHistory);
  const available = status.value?.filter(usable).sort((a, b) => Number(b.state === 'aiReady') - Number(a.state === 'aiReady')) ?? [];
  return <main className="ai-page content-container">
    {(status.loading || records.loading) && <Loading />}
    <ErrorText error={status.error} onRetry={status.refresh} />
    <ErrorText error={records.error} onRetry={records.refresh} />
    {records.value && !status.loading && <Conversation initial={records.value} project={project} available={available.map((item) => item.id)} settings={settings} />}
  </main>;
}
