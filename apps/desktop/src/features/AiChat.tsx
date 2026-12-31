import { useTabSession } from '../tabSession';
import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ArrowUp, Bot, Check, ChevronDown, Copy, History, Paperclip, Pin, PinOff, Plus, Search, Settings2, Trash2, X } from 'lucide-react';
import { dispatch, errorMessage, type AiId, type AiModel, type Project, type AiExcerpt as Excerpt, type AiTurn as Turn, type ChatSummary, type ChatTarget } from '../api';
import { Empty, ErrorText, Filter, Loading, Markdown, Modal, SearchForm, useActions, useDirty, useResource } from '../components/ui';
import { useLanguage } from '../i18n';
import { providers, readProviders, usable } from './AiConnections';
import { ChatActivity, TerminalAccess } from './ChatActivity';
import { RequestSuggestions } from './RequestSuggestions';
import { SkillImport } from './SkillImport';
import { isSkillFile, requestsSkillImport } from './skillFile';
import { pastedFiles } from './chatFiles';
import { ChatPrompt } from './ChatPrompt';
import { copyText } from './copyText';
import { ChatUsage } from './ChatUsage';
import { conversationContext } from './conversationContext';
import { advanceQueue, currentJobs, forgetChat, removeQueued, retry, sendMessage, useChatJobs, useStream } from './chatJobs';

const ImageThumbnail = memo(function ImageThumbnail({ data }: { data: string }) {
  // The host returns only PNG, JPEG and WebP images, regardless of file extension.
  const type = data.startsWith('/9j') ? 'jpeg' : data.startsWith('UklG') ? 'webp' : 'png';
  return <img alt="" src={`data:image/${type};base64,${data}`} />;
});

const Answer = memo(Markdown);

async function historyFor(projectId?: string, query?: string) {
  const scopes = projectId ? [projectId, null] : [null];
  return (await Promise.all(scopes.map(project_id => dispatch('list_ai_chats', { project_id, query })))).flat();
}

function CopyButton({ label, value }: { label: string; value: string | (() => string) }) {
  const { notice } = useActions();
  const { t } = useLanguage();
  return <button className="icon-button small" title={label} aria-label={label} onClick={async () => {
    try { await copyText(typeof value === 'string' ? value : value()); notice(t('copied')); }
    catch (reason) { notice(errorMessage(reason), true); }
  }}><Copy size={14} /></button>;
}

function StreamingAnswer({ request, provider, follow }: {
  request: string; provider: AiId; follow: React.RefObject<boolean>;
}) {
  const { t } = useLanguage();
  const text = useStream(request);
  const node = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (text && follow.current) node.current?.scrollIntoView({ block: 'end' });
  }, [text, follow]);
  return <>
    <div className="ai-byline" role="status"><Bot size={16} />{text ? providers[provider] : t('aiThinking')}</div>
    <div ref={node} className="ai-stream" aria-live="off">{text}</div>
    {text && <CopyButton label={t('aiCopyAnswer')} value={text} />}
  </>;
}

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
      const title = row.title || row.path || row.source?.path || row.id;
      const text = row.body;
      return <button key={index} className="ai-excerpt" onClick={() => add({ title, text })}>
        <strong><Plus size={14} /> {title}</strong><span>{text}</span>
      </button>;
    })}
  </Modal>;
}

type HistoryData = { target?: ChatTarget; chats: ChatSummary[]; recent?: ChatSummary; turns: Turn[] };
type Attachment = { excerpt: Excerpt; image?: string; binary?: string };
const effortLabels: Record<string, [string, string]> = {
  none: ['없음', 'None'], minimal: ['최소', 'Minimal'], low: ['낮음', 'Low'], medium: ['중간', 'Medium'],
  high: ['높음', 'High'], xhigh: ['매우 높음', 'Extra High'], max: ['최대', 'Max'],
  ultra: ['울트라', 'Ultra'], persistent: ['지속', 'Persistent'],
};

function ModelPicker({ provider, available, model, effort, disabled, changeProvider, changeModel, changeEffort }: {
  provider: AiId; available: AiId[]; model?: string; effort?: string; disabled: boolean;
  changeProvider: (provider: AiId) => Promise<boolean>;
  changeModel: (model?: string) => void; changeEffort: (effort?: string) => void;
}) {
  const { t, language } = useLanguage();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const load = useCallback(async () => ({ provider, models: await dispatch('ai_models', { provider }) }), [provider]);
  const catalog = useResource(load, open && available.includes(provider));
  const models = catalog.value?.provider === provider ? catalog.value.models : [];
  const selected = models.find((item) => item.id === model) ?? (!model ? models.find((item) => item.is_default) : undefined);
  const needle = query.trim().toLowerCase();
  const visible = models.filter(({ id, name }) => (id + ' ' + name).toLowerCase().includes(needle));
  const showDefault = t('aiDefaultModel').toLowerCase().includes(needle);
  const displayedEffort = effort || selected?.default_effort;
  const displayEffort = (value: string) => effortLabels[value]?.[language === 'ko' ? 0 : 1] ?? value;
  const close = () => { setOpen(false); setQuery(''); };
  const finish = () => { close(); trigger.current?.focus(); };
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      if (event.target instanceof Node && !root.current?.contains(event.target)) {
        setOpen(false);
        setQuery('');
      }
    };
    document.addEventListener('pointerdown', outside);
    return () => document.removeEventListener('pointerdown', outside);
  }, [open]);

  return <div className="ai-model" ref={root} onKeyDown={(event) => {
    if (open && event.key === 'Escape') { event.stopPropagation(); finish(); }
  }}>
    <button className="ai-model-trigger" ref={trigger} type="button" disabled={disabled} aria-expanded={open}
      aria-label={t('aiModel')} onClick={() => open ? close() : setOpen(true)}>
      <Bot size={16} /><span>{selected?.name ?? model ?? providers[provider]}</span>
      {displayedEffort && <small>{displayEffort(displayedEffort)}</small>}
      <ChevronDown size={13} />
    </button>
    {open && !disabled && <div className="ai-model-popup" role="group" aria-label={t('aiModel')}>
      <div className="ai-model-providers" role="group" aria-label={t('aiProvider')}>
        {available.map((id) => <button type="button" key={id} aria-pressed={id === provider} onClick={() => {
          void changeProvider(id).then((changed) => { if (changed) setQuery(''); });
        }}>{providers[id]}</button>)}
      </div>
      <div className="ai-model-grid">
        <div>
          <label className="ai-model-search"><Search size={16} /><input autoFocus value={query}
            aria-label={t('aiModelSearch')} placeholder={t('aiModelSearch')} onChange={(event) => setQuery(event.target.value)} /></label>
          <div className="ai-model-options">
            {showDefault &&
              <button type="button" aria-pressed={!model} onClick={() => { changeModel(); if (!models.some((item) => item.is_default && item.efforts.length)) finish(); }}>{t('aiDefaultModel')}{!model && <Check size={15} />}</button>}
            {catalog.loading && <Loading />}
            {visible.map((item: AiModel) => <button type="button" key={item.id} aria-pressed={model === item.id}
              onClick={() => { changeModel(item.id); if (!item.efforts.length) finish(); }}>{item.name}{model === item.id && <Check size={15} />}</button>)}
            {!showDefault && !catalog.loading && !visible.length && <small>{t('noResults')}</small>}
          </div>
        </div>
        {!!selected?.efforts.length && <div className="ai-model-options ai-model-efforts">
          <strong>{t('aiReasoning')}</strong>
          <button type="button" aria-pressed={!effort} onClick={() => { changeEffort(); finish(); }}>
            {t('aiDefaultEffort')}{!effort && <Check size={15} />}
          </button>
          {selected.efforts.map((value) => <button type="button" key={value} aria-pressed={effort === value} onClick={() => {
            changeEffort(value); finish();
          }}>{displayEffort(value)}{effort === value && <Check size={15} />}</button>)}
        </div>}
      </div>
    </div>}
  </div>;
}

function Conversation({ initial, project, available, settings }: {
  initial: HistoryData; project?: Project; available: AiId[]; settings: () => void;
}) {
  const { confirm, notice } = useActions();
  const { t, known, date } = useLanguage();
  const [chats, setChats] = useState(initial.chats);
  const [active, setActive] = useState(initial.recent);
  const session = useTabSession();
  useEffect(() => { session?.remember({ chatId: active?.id }); }, [session, active?.id]);
  const [selected, setSelected] = useState<AiId>();
  const [model, setModel] = useState<string>();
  const [effort, setEffort] = useState<string>();
  const [showHistory, setShowHistory] = useState(false);
  const [savedTurns, setTurns] = useState(initial.turns);
  const jobs = useChatJobs();
  const visible = jobs.filter(job => !job.chat.project_id || job.chat.project_id === project?.id);
  const job = visible.find(item => item.chat.id === active?.id);
  const turns = job?.turns ?? savedTurns;
  const sending = job && job.state !== 'done' && job.state !== 'paused' ? job : undefined;
  const waiting = sending?.state === 'asking' || sending?.state === 'saving';
  const failed = sending?.state === 'failed' || sending?.state === 'unsaved';
  const byId = new Map(visible.map(item => [item.chat.id, item]));
  const [search, setSearch] = useState('');
  const [query, setQuery] = useState('');
  useEffect(() => {
    const timer = setTimeout(() => setQuery(search.trim()), 180);
    return () => clearTimeout(timer);
  }, [search]);
  const matches = useResource(useCallback(async () => {
    const found = await historyFor(project?.id, query);
    const stored = new Set(chats.map(chat => chat.id));
    return new Set(found.map(chat => chat.id).filter(id => stored.has(id)));
  }, [project?.id, query, chats]), Boolean(query));
  const records = [...visible.map(item => ({ ...item.chat, updated_at: item.state === 'asking'
    ? item.message.asked_at ?? item.chat.updated_at : item.answered_at ?? item.chat.updated_at })),
    ...chats.filter(chat => !byId.has(chat.id))]
    .filter(chat => !query || matches.value?.has(chat.id) ||
      [chat.title, byId.get(chat.id)?.message.question].some(value => value?.toLowerCase().includes(query.toLowerCase())))
    .sort((a, b) => Number(!!b.pinned) - Number(!!a.pinned) || Date.parse(b.updated_at) - Date.parse(a.updated_at));
  const provider = active?.provider ?? selected ?? available[0];
  const connected = available.includes(provider);
  const [scope, setScope] = useState(initial.recent ? initial.recent.project_id : project?.id ?? null);
  const scopedProject = scope && project?.id === scope ? project : undefined;
  const [context, setContext] = useState(true);
  const [input, setInput] = useState('');
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [review, setReview] = useState<{ files: Excerpt[]; fromSubmit?: boolean }>();
  const skillFiles = useMemo(() => attachments.map(item => item.excerpt).filter(isSkillFile), [attachments]);
  const [attach, setAttach] = useState(false);
  const [picking, setPicking] = useState(false);
  const fileQueue = useRef<Promise<void> | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const follow = useRef(true);
  const [target, setTarget] = useState(initial.target);
  const match = useRef<HTMLDivElement>(null);
  const latest = useRef<HTMLDivElement>(null);
  const composing = useRef(false);
  const dirty = Boolean(input.trim() || attachments.length);
  const locked = busy || picking;
  const nativeImages = provider === 'codex' || provider === 'claude';
  const hasEncodedFiles = attachments.some(item => item.binary || (!nativeImages && item.image));
  useDirty(locked || dirty);
  useEffect(() => {
    for (const item of jobs) {
      if (item.state !== 'done' || (item.chat.project_id && item.chat.project_id !== project?.id)) continue;
      setChats(previous => [item.chat, ...previous.filter(chat => chat.id !== item.chat.id)]);
      if (active?.id === item.chat.id) {
        setActive(item.chat);
        setTurns(item.turns);
      }
      forgetChat(item.request);
    }
  }, [jobs, active?.id, project?.id]);
  useEffect(() => {
    follow.current = !match.current;
    match.current?.scrollIntoView({ block: 'start' });
  }, [active?.id]);
  useEffect(() => {
    if (follow.current) latest.current?.scrollIntoView({ block: 'end' });
  }, [turns, sending?.answer, sending?.request]);

  const discard = () => !dirty || confirm({ title: t('dirty'), action: t('discard'), danger: true });
  const reset = (chat: ChatSummary | undefined, messages: Turn[], nextScope: string | null, next?: AiId) => {
    setTarget(undefined);
    setActive(chat);
    setSelected(next);
    setModel(undefined);
    setEffort(undefined);
    setScope(nextScope);
    setContext(true);
    setTurns(messages);
    setInput('');
    setAttachments([]);
    setError('');
    setShowHistory(false);
  };
  const newChat = async (nextScope: string | null) => {
    if (!await discard()) return;
    reset(undefined, [], nextScope, connected ? provider : available[0]);
  };
  const changeProvider = async (next: AiId) => {
    if (locked || next === provider) return false;
    if (active && !await confirm({ title: t('aiSwitch'), action: t('aiNew') })) return false;
    setTarget(undefined);
    setActive(undefined);
    setTurns([]);
    setSelected(next);
    setModel(undefined);
    setEffort(undefined);
    setError('');
    return true;
  };
  const open = async (chat: ChatSummary) => {
    if (chat.id === active?.id) { setShowHistory(false); return; }
    if (!await discard()) return;
    setBusy(true);
    try {
      const live = currentJobs().find(item => item.chat.id === chat.id);
      reset(chat, live?.turns ?? await dispatch('get_ai_chat', chat), chat.project_id);
    } catch (reason) { notice(errorMessage(reason), true); }
    finally { setBusy(false); }
  };
  const pin = async (chat: ChatSummary) => {
    setBusy(true);
    try {
      const next = { ...chat, pinned: !chat.pinned };
      await dispatch('pin_ai_chat', next);
      setChats(items => items.map(item => item.id === chat.id ? next : item));
      if (active?.id === chat.id) setActive(next);
    } catch (reason) { notice(errorMessage(reason), true); }
    finally { setBusy(false); }
  };
  const remove = async (chat: ChatSummary) => {
    if (chat.id === active?.id && !await discard()) return;
    if (!await confirm({ title: t('aiDelete'), description: chat.title, action: t('delete'), danger: true })) return;
    setBusy(true);
    try {
      await dispatch('delete_ai_chat', chat);
      setChats((items) => items.filter((item) => item.id !== chat.id));
      if (chat.id === active?.id) reset(undefined, [], scope, connected ? provider : available[0]);
    } catch (reason) { notice(errorMessage(reason), true); }
    finally { setBusy(false); }
  };
  const add = (attachment: Attachment) => {
    setAttachments((items) => [...items, attachment]);
  };
  const readFiles = async (clipboard?: File[]) => {
    try {
      const files = clipboard ? await pastedFiles(clipboard) : await dispatch('ai_attach_file', {});
      const errors: string[] = [];
      const selected: Attachment[] = [];
      for (const file of files ?? []) {
        if ('error' in file) { errors.push(file.error); continue; }
        const { title, text, image_base64, binary_base64 } = file;
        selected.push({ excerpt: { title, text, file: true }, image: image_base64, binary: binary_base64 });
      }
      setAttachments(items => [...items, ...selected]);
      if (errors.length) setError(previous => [previous, ...errors].filter(Boolean).join('\n'));
    } catch (reason) { setError(errorMessage(reason)); }
  };
  const attachFiles = (clipboard?: File[]) => {
    if (!fileQueue.current) setError('');
    setPicking(true);
    const pending = (fileQueue.current ?? Promise.resolve()).then(() => readFiles(clipboard));
    fileQueue.current = pending;
    void pending.finally(() => {
      if (fileQueue.current !== pending) return;
      fileQueue.current = null;
      setPicking(false);
    });
  };

  const recentContext = useMemo(() => conversationContext(turns), [turns]);
  const canSend = connected && !locked && (!failed || (sending.state === 'failed' && !sending.queue.length)) && Boolean(input.trim());
  const submit = (chatOnly = false) => {
    if (!canSend || composing.current) return;
    const question = input.trim();
    if (!chatOnly && scopedProject && requestsSkillImport(question)) {
      const files = attachments.length ? skillFiles : turns.at(-1)?.excerpts.filter(isSkillFile);
      if (files?.length) {
        setReview({ files, fromSubmit: true });
        return;
      }
    }
    const excerpts = attachments.map(item => item.excerpt);
    const images = attachments.flatMap(item => nativeImages && item.image ? [item.image] : []);
    const encoded = attachments.map(item => item.binary ?? (nativeImages ? undefined : item.image));
    const chat = job?.chat ?? active ?? {
      id: crypto.randomUUID(), provider, project_id: scope, title: question.slice(0, 80), updated_at: new Date().toISOString(),
    };
    follow.current = true;
    setTarget(undefined);
    setActive(chat);
    setError('');
    setInput('');
    setAttachments([]);
    sendMessage(chat, turns, {
      question, excerpts, encoded, project_id: context ? scopedProject?.id ?? null : null,
      ...(model ? { model } : {}), ...(effort ? { effort } : {}), ...(images.length ? { images } : {}),
    });
  };
  const matchedTurn = target && active?.id === target.id ? target.turn : -1;
  const importButton = (files: Excerpt[]) => scopedProject && files.length > 0 &&
    <button className="button secondary compact" disabled={locked} onClick={() => setReview({ files })}>{t('addLibrarySkill')}</button>;
  const timestamp = (value?: string | null) => value && <time dateTime={value}>{date(value)}</time>;
  const questionBubble = (turn: Pick<Turn, 'question' | 'excerpts' | 'asked_at'>) => <div className="ai-question">
    <p>{turn.question}</p>
    {turn.excerpts.map((item, i) => item.text
      ? <details key={i}><summary>{item.title}</summary><p>{item.text}</p></details>
      : <small key={i}>{item.title}</small>)}
    {importButton(turn.excerpts.filter(isSkillFile))}
    <div className="ai-message-meta">{timestamp(turn.asked_at)}<CopyButton label={t('aiCopyQuestion')} value={turn.question} /></div>
  </div>;

  return <>
    <section className="ai-thread" aria-label={t('aiChat')}>
      <header className="ai-thread-toolbar">
        <div className="ai-title">
          {active && <strong title={job?.chat.title ?? active.title}>{job?.chat.title ?? active.title}</strong>}
          <span>{scopedProject?.name ?? t('aiGeneral')}</span>
        </div>
        <div className="button-row">
          {turns.length > 0 && <CopyButton label={t('aiCopyChat')} value={() => turns.map(turn =>
            [t('aiUserLabel'), turn.question, providers[provider], turn.answer].join('\n')).join('\n\n')} />}
          <button className="button secondary compact ai-history-toggle" aria-expanded={showHistory} aria-controls="ai-history"
            onClick={() => setShowHistory(!showHistory)}><History size={15} />{t('aiHistory')}</button>
          <button className="button secondary compact" onClick={settings}><Settings2 size={15} />{t('aiConnections')}</button>
        </div>
      </header>
      <div className="ai-log" aria-live="polite" onScroll={({ currentTarget: log }) => {
        follow.current = log.scrollHeight - log.scrollTop - log.clientHeight < 60;
      }}>
        {!turns.length && !sending && <Empty icon={Bot} title={t('aiStart')} description={t(connected ? 'aiAbout' : 'aiNoProvider')} />}
        {turns.map((turn, index) => <div className="ai-turn" key={index} data-match={matchedTurn === index || undefined}
          ref={matchedTurn === index ? match : !sending && index === turns.length - 1 ? latest : undefined}>
          {questionBubble(turn)}
          <ChatActivity items={turn.activities} />
          <strong className="ai-byline"><Bot size={16} />{providers[provider]}</strong>
          <Answer body={turn.answer} />
          <div className="ai-message-meta">{timestamp(turn.answered_at)}<CopyButton label={t('aiCopyAnswer')} value={turn.answer} /></div>
          {turn.interruption && <p role="status" className="config-hint">{t(turn.interruption === 'timeout' ? 'aiPartialTimeout' : 'aiPartialError')}</p>}
        </div>)}
        {sending && <div className="ai-turn" ref={latest}>
          {questionBubble(sending.message)}
          <ChatActivity items={sending.activities} request={sending.state === 'asking' ? sending.request : undefined} />
          {sending.state === 'asking' ? <StreamingAnswer request={sending.request} provider={provider} follow={follow} /> : <>
            <strong className="ai-byline"><Bot size={16} />{providers[provider]}</strong>
            {sending.state === 'failed' ? <div className="ai-stream">{sending.answer}</div> : <Answer body={sending.answer} />}
            {sending.answer && <div className="ai-message-meta">{timestamp(sending.answered_at)}<CopyButton label={t('aiCopyAnswer')} value={sending.answer} /></div>}
          </>}
        </div>}
      </div>
      <ErrorText error={known(error)} />
      {failed && sending && <div className="button-row">
        <ErrorText error={sending.state === 'unsaved' ? t('aiSaveError') : known(sending.error ?? 'aiFailed')} onRetry={() => retry(sending)} />
        <button className="button secondary compact" onClick={() => {
          if (!sending.queue.length && !turns.length) setActive(undefined);
          advanceQueue(sending);
        }}>{t('discard')}</button>
      </div>}
      {scopedProject && active && !sending && turns.length > 0 &&
        <RequestSuggestions key={`${active.id}:${turns.length}:${chats.length}`} projectId={scopedProject.id} chatId={active.id} />}
      {!connected && active && <p className="config-hint">{t('aiReadOnly')}</p>}
      {!!available.length && <div className="ai-compose">
        {job && job.queue.length > 0 && <div className="button-row ai-attachments ai-queue">
          <small>{t('aiQueued')}</small>
          {job.queue.map((message, i) => <button key={i} className="chip" title={message.question}
            aria-label={t('delete') + ' ' + message.question} onClick={() => removeQueued(job.request, i)}>
            <span>{message.question}</span><X size={13} />
          </button>)}
          {job.state === 'paused' && <button className="button secondary compact" disabled={!connected || locked}
            onClick={() => advanceQueue(job)}>{t('aiResumeQueue')}</button>}
        </div>}
        {scopedProject && <label className="ai-context">
          <input type="checkbox" checked={context} disabled={locked} aria-describedby="ai-privacy"
            onChange={(event) => setContext(event.target.checked)} />{t('aiContext')}
        </label>}
        {active && scopedProject && (provider === 'codex' || provider === 'claude') &&
          <TerminalAccess key={active.id} chatId={active.id} projectId={scopedProject.id}
            step={sending?.activities.filter(item => item.tool === 'run_terminal').at(-1)} />}
        {attachments.length > 0 && <div className="button-row ai-attachments">{attachments.map(({ excerpt, binary, image }, i) =>
          <button key={i} className="chip" disabled={locked} onClick={() => setAttachments((items) => items.filter((_, j) => i !== j))}
            title={excerpt.title}
            aria-label={t('delete') + ' ' + excerpt.title}>
            {image && <ImageThumbnail data={image} />}
            <span>{excerpt.title}{(binary || (!nativeImages && image)) && ' · Base64'}</span><X size={13} /></button>)}</div>}
        {attachments.some(item => item.excerpt.file) && <p className="config-hint">{t('aiReviewFiles')}</p>}
        {importButton(skillFiles)}
        {!scopedProject && skillFiles.length > 0 && <p className="config-hint">{t('skillNeedsProject')}</p>}
        {hasEncodedFiles && <p className="config-hint">{t('aiEncodedFiles')}</p>}
        {connected && <ChatPrompt value={input} onChange={setInput} submit={() => submit()} composing={composing}
          onFiles={attachFiles} disabled={busy} hasFiles={picking || attachments.length > 0} lastTurn={sending ? undefined : turns.at(-1)} />}
        <div className="ai-compose-toolbar">
          <div className="button-row">
            {connected && <ChatUsage provider={provider} settings={settings} />}
            {connected && <button className="button secondary compact" title={t('aiFileTypes')}
              disabled={locked} onClick={() => attachFiles()}>
              <Paperclip size={14} />{t(picking ? 'aiReadingFiles' : 'aiAttachFile')}</button>}
            {scopedProject && connected && <button className="button secondary compact"
              disabled={locked} onClick={() => setAttach(true)}>{t('aiAttach')}</button>}
          </div>
          <div className="ai-send-controls">
            <ModelPicker provider={provider} available={available} model={model} effort={effort} disabled={locked}
              changeProvider={changeProvider} changeModel={(next) => { setModel(next); setEffort(undefined); }} changeEffort={setEffort} />
            {sending?.state === 'asking' && <button className="button secondary compact"
              onClick={() => void dispatch('ai_cancel', { request: sending.request }).catch(() => setError('aiFailed'))}>{t('cancel')}</button>}
            {connected && <button className="button primary ai-send" aria-label={t(waiting ? 'aiQueue' : 'aiAsk')}
              title={t(waiting ? 'aiQueue' : 'aiAsk')} disabled={!canSend} onClick={() => submit()}><ArrowUp size={19} /></button>}
          </div>
        </div>
      </div>}
      <p className="config-hint ai-privacy" id="ai-privacy">{t('aiPrivacy')}{scopedProject && context && <> {t('aiContextPrivacy')}</>}{recentContext.summary && <> {t('aiCompressed')}</>}</p>
    </section>
    <aside className={showHistory ? 'ai-history is-open' : 'ai-history'} id="ai-history" aria-label={t('aiHistory')}>
      <div className="ai-history-heading">
        <h2><History size={16} />{t('aiHistory')}</h2>
        <button className="button secondary compact" disabled={locked || !available.length}
          onClick={() => void newChat(project?.id ?? null)}><Plus size={15} />{t('aiNew')}</button>
      </div>
      {project && <button className="ai-general-button" disabled={locked || !available.length} onClick={() => void newChat(null)}>{t('aiNewGeneral')}</button>}
      <Filter icon={Search} label={t('aiHistorySearch')} value={search} onChange={setSearch} />
      {query && <ErrorText error={matches.error} onRetry={matches.refresh} />}
      <div className="ai-history-list">
        {!records.length && !matches.loading && <p className="config-hint">{t(query ? 'noResults' : 'aiEmptyHistory')}</p>}
        {records.map((chat) => {
          const state = byId.get(chat.id)?.state;
          const status = state === 'asking' || state === 'saving' ? t('aiRunning')
            : state === 'failed' || state === 'unsaved' || state === 'paused' ? t('aiPaused') : date(chat.updated_at);
          return <div key={chat.id} className="ai-history-row">
            <button className="ai-record" aria-current={chat.id === active?.id} disabled={locked} onClick={() => void open(chat)}>
              <strong>{chat.title}</strong>
              <small>{providers[chat.provider]} · {chat.project_id ? project?.name : t('aiGeneral')}<br />{status}</small>
            </button>
            <div className="ai-history-actions">
            <button className="icon-button small" disabled={locked || Boolean(state)} aria-pressed={!!chat.pinned}
              aria-label={t(chat.pinned ? 'aiUnpin' : 'aiPin') + ' ' + chat.title} title={t(chat.pinned ? 'aiUnpin' : 'aiPin')}
              onClick={() => void pin(chat)}>{chat.pinned ? <PinOff size={14} /> : <Pin size={14} />}</button>
            <button className="icon-button small" disabled={locked || Boolean(state)} aria-label={t('delete') + ' ' + chat.title}
              onClick={() => void remove(chat)}><Trash2 size={15} /></button></div>
          </div>;
        })}
      </div>
    </aside>
    {attach && scopedProject && <Attach project={scopedProject} close={() => setAttach(false)}
      add={(excerpt) => { add({ excerpt }); setAttach(false); }} />}
    {review && scopedProject && <SkillImport projectId={scopedProject.id} projectName={scopedProject.name} files={review.files}
      close={() => setReview(undefined)} send={review.fromSubmit ? () => { setReview(undefined); submit(true); } : undefined}
      saved={file => {
        if (review.fromSubmit) setInput('');
        setAttachments(items => items.filter(item => item.excerpt !== file));
        setReview(undefined);
      }} />}
  </>;
}

export function AiChat({ project, settings, target }: { project?: Project; target?: ChatTarget; settings: () => void }) {
  const status = useResource(readProviders);
  const session = useTabSession();
  const [restored] = useState(session?.snapshot.chatId);
  const missing = useLanguage().t('aiChatMissing');
  const readHistory = useCallback(async () => {
    const chats = await historyFor(project?.id);
    const scope = project?.id ?? null;
    const preferred = target?.id ?? restored;
    const live = currentJobs().find(item => preferred ? item.chat.id === preferred : item.chat.project_id === scope);
    const chosen = live?.chat ?? chats.find(chat => chat.id === preferred);
    if (target && (!chosen || chosen.project_id !== target.project_id)) throw new Error(missing);
    const recent = chosen ?? chats.find(chat => chat.project_id === scope);
    const turns = live?.turns ?? (recent ? await dispatch('get_ai_chat', recent) : []);
    return { chats, recent, turns, target };
  }, [project?.id, restored, target, missing]);
  const records = useResource(readHistory);
  const available = status.value?.filter(usable).sort((a, b) => Number(b.state === 'aiReady') - Number(a.state === 'aiReady')) ?? [];
  return <main className="ai-page content-container">
    {(status.loading || records.loading) && <Loading />}
    <ErrorText error={status.error} onRetry={status.refresh} />
    <ErrorText error={records.error} onRetry={records.refresh} />
    {records.value && !status.loading && <Conversation initial={records.value} project={project} available={available.map((item) => item.id)} settings={settings} />}
  </main>;
}
