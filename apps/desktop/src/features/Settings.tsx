import { clearChatJobs } from './chatJobs';
import { useCallback, useEffect, useState } from 'react';
import { ArchiveRestore, Copy, DatabaseBackup, Download, Gauge, HardDrive, Keyboard, Monitor, Plug, RefreshCw, Settings2 } from 'lucide-react';
import { dispatch, errorMessage, performanceModes, type Language, type PerformanceMode, type Project, type Settings as UserSettings, type Theme } from '../api';
import { ErrorText, Loading, useActions, useResource } from '../components/ui';
import { Updates, type useUpdates } from './Updates';
import { AiConnections } from './AiConnections';
import { OAuthSettings } from './OAuth';
import { tabLimit, workspaceShortcuts } from '../workspaceTabs';
import { useLanguage } from '../i18n';
import { clientFiles, mcpConfig, type Client, type Transport } from './mcp-config';

async function copyText(value: string) {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(value);
      return;
    } catch {
      // 일부 네이티브 WebView에서 Clipboard API를 제공하지 않아 선택 복사를 시도한다.
    }
  }
  const field = document.createElement('textarea');
  const focused = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
  field.value = value;
  field.className = 'clipboard-field';
  field.setAttribute('readonly', '');
  document.body.append(field);
  field.select();
  try {
    if (!document.execCommand('copy')) throw new Error('Clipboard unavailable');
  } finally {
    field.remove();
    focused?.focus();
  }
}

export function Settings({ settings, onSettings, onRestore, guardRestore, updates }: {
  updates: ReturnType<typeof useUpdates>;
  guardRestore: () => Promise<boolean>;
  settings: UserSettings; onSettings: (settings: UserSettings) => void; onRestore: () => Promise<void>;
}) {
  const { t, date, language } = useLanguage();
  const { confirm, notice } = useActions();
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const limit = tabLimit(settings.tab_limit);
  const [tabs, setTabs] = useState(String(limit));
  useEffect(() => setTabs(String(limit)), [limit]);
  const validTabs = Number.isSafeInteger(Number(tabs)) && Number(tabs) >= 1;
  const [retention, setRetention] = useState(settings.backup_retention?.toString() ?? '');
  useEffect(() => setRetention(settings.backup_retention?.toString() ?? ''), [settings.backup_retention]);
  const intervals = [...new Set([0, 6, 12, 24, 48, 168, settings.backup_interval_hours ?? 0])].sort((first, second) => first - second);
  const [download, setDownload] = useState(() => modelRequest !== undefined);
  const readBackups = useCallback(() => dispatch('list_backups', {}), []);
  const readModel = useCallback(() => dispatch('get_embedding_status', {}), []);
  const readAutostart = useCallback(() => dispatch('get_autostart', {}), []);
  const backups = useResource(readBackups);
  const model = useResource(readModel);
  const autostart = useResource(readAutostart);
  const key = /Mac/i.test(navigator.platform) ? '⌘' : 'Ctrl';
  useEffect(() => {
    if (!modelRequest) return;
    let active = true;
    const check = window.setInterval(() => {
      if (active && !modelRequest) {
        setDownload(false);
        void readModel().then(model.setValue, () => undefined);
        window.clearInterval(check);
      }
    }, 800);
    return () => { active = false; window.clearInterval(check); };
  }, [model.setValue, readModel]);

  const run = async (name: string, action: () => Promise<void>) => {
    if (busy) return;
    setBusy(name);
    setError('');
    try { await action(); } catch (reason) { setError(errorMessage(reason)); } finally { setBusy(''); }
  };
  const update = (patch: UserSettings, showNotice = false) => {
    void run('settings', async () => {
      const saved = await dispatch('save_settings', patch);
      onSettings({ ...settings, ...saved, ...patch });
      if (showNotice) notice(t('saved'));
    });
  };
  const backup = () => {
    void run('backup', async () => {
      const result = await dispatch('backup', {});
      backups.refresh();
      notice(result.path);
    });
  };
  const restore = async (name: string) => {
    if (!await confirm({ title: t('backupConfirm'), description: name, action: t('restore'), danger: true })) return;
    if (!await guardRestore()) return;
    void run('restore', async () => {
      clearChatJobs();
      await dispatch('restore_backup', { name });
      await onRestore();
      backups.refresh();
      notice(t('restored'));
    });
  };
  const prepare = async () => {
    if (download || modelRequest || !await confirm({ title: t('modelDownloadConfirm'), description: t('modelDownloadHint'), action: t('modelPrepare') })) return;
    setDownload(true);
    setError('');
    modelRequest = dispatch('prepare_model', {});
    try {
      await modelRequest;
      notice(t('modelReady'));
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      modelRequest = undefined;
      setDownload(false);
      model.refresh();
    }
  };
  return <div className="page-scroll"><main className="settings-page content-container">
    <header className="page-heading"><div><h1>{t('settings')}</h1></div><Settings2 size={24} className="heading-icon" /></header>
    <ErrorText error={error} />
    <section className="settings-card">
      <h2><Monitor size={18} />{t('appearance')}</h2>
      <div className="setting-row"><span>{t('language')}</span>
        <select value={settings.language ?? 'ko'} aria-label={t('language')} disabled={Boolean(busy)} onChange={(event) => update({ language: event.target.value as Language })}>
          <option value="ko">한국어</option><option value="en">English</option>
        </select>
      </div>
      <div className="setting-row"><span>{t('theme')}</span>
        <div className="segmented" role="group" aria-label={t('theme')}>
          {(['system', 'light', 'dark'] as const).map((theme) => <button key={theme} disabled={Boolean(busy)} aria-pressed={(settings.theme ?? 'system') === theme} onClick={() => update({ theme: theme as Theme })}>{t(theme)}</button>)}
        </div>
      </div>
      <form className="setting-row wrap" onSubmit={event => {
        event.preventDefault();
        if (validTabs) update({ tab_limit: Number(tabs) }, true);
      }}>
        <label className="setting-row-text" htmlFor="tab-limit"><strong>{t('tabLimit')}</strong><small>{t('tabLimitHint')}</small></label>
        <div className="button-row">
          <input id="tab-limit" aria-label={t('tabLimit')} className="number-input" type="number" required min={1} step={1}
            value={tabs} onChange={event => setTabs(event.target.value)} />
          <button className="button secondary compact" disabled={Boolean(busy) || !validTabs || Number(tabs) === limit}>{t('save')}</button>
        </div>
      </form>
      <div className="setting-row"><span>{t('autostart')}</span>
        {autostart.loading && <Loading />}
        <ErrorText error={autostart.error} onRetry={autostart.refresh} />
        {typeof autostart.value === 'boolean' && <input className="switch" aria-label={t('autostart')} type="checkbox" role="switch" checked={autostart.value} disabled={Boolean(busy)} onChange={(event) => {
          const enabled = event.target.checked;
          void run('autostart', async () => autostart.setValue(await dispatch('set_autostart', { enabled })));
        }} />}
      </div>
    </section>
    <AiConnections />
    <Updates state={updates} disabled={Boolean(busy) || download} />
    <PerformanceSettings settings={settings} disabled={Boolean(busy)} onSave={(patch) => update(patch, true)} />
    <section className="settings-card">
      <h2><HardDrive size={18} />{t('embedding')}</h2>
      {model.loading && <Loading />}
      <ErrorText error={model.error} onRetry={model.refresh} />
      {model.value && <>
        <div className="setting-row wrap"><div className="setting-row-text">
          <span className={`chip ${model.value.ready ? 'success-chip' : 'neutral'}`}>{t(model.value.ready ? 'modelReady' : 'modelMissing')}</span>
          <p>{model.value.message}</p></div>
          <div className="button-row">
            {!model.value.ready && <button className="button secondary" disabled={download} onClick={() => void prepare()}><Download size={16} />{t(download ? 'modelDownloading' : 'modelPrepare')}</button>}
            <button className="icon-button" title={t('refresh')} aria-label={t('refresh')} onClick={() => {
              setDownload(modelRequest !== undefined);
              model.refresh();
            }}><RefreshCw size={15} /></button>
          </div></div>
        <div className="setting-row wrap"><span>{t('modelDirectory')}</span><code>{model.value.model_dir}</code></div>
      </>}
    </section>
    <section className="settings-card">
      <label className="setting-row">
        <span className="setting-row-text">
          <strong>{language === 'ko' ? '검색어 기록' : 'Log search queries'}</strong>
          <small>{language === 'ko' ? '모든 프로젝트의 검색어와 작업 검색어를 이 기기에 저장해 통계와 검색 품질 평가에 사용합니다. 끄면 저장된 평가용 검색어와 벤치마크 이력이 삭제되고 정기 평가가 해제됩니다.' : 'Store search and task queries from all projects locally for usage statistics and retrieval evaluation. Turning this off deletes stored queries and benchmark history and disables scheduled evaluation.'}</small>
        </span>
        <input type="checkbox" checked={settings.search_log_queries === true} disabled={Boolean(busy)}
          onChange={(event) => update({ search_log_queries: event.target.checked })} />
      </label>
    </section>
    <section className="settings-card">
      <h2><DatabaseBackup size={18} />{t('backups')}</h2>
      <div className="setting-row wrap"><p>{t('backupDescription')}</p>
        <button className="button secondary" disabled={Boolean(busy)} onClick={backup}><DatabaseBackup size={15} />{t('backupCreate')}</button></div>
      <label className="setting-row"><span>{t('autoBackup')}</span>
        <select value={settings.backup_interval_hours ?? 0} aria-label={t('autoBackup')} disabled={Boolean(busy)} onChange={(event) => update({ backup_interval_hours: Number(event.target.value) })}>
          {intervals.map((interval) => <option key={interval} value={interval}>{interval === 0 ? t('off') : `${interval} ${t('hours')}`}</option>)}
        </select>
      </label>
      <form className="setting-row" onSubmit={(event) => { event.preventDefault(); update({ backup_retention: Number(retention) }); }}>
        <label htmlFor="backup-retention">{t('backupRetention')}</label>
        <div className="button-row"><input id="backup-retention" className="number-input" type="number" min={1} max={1000} required placeholder="∞" value={retention} onChange={(event) => setRetention(event.target.value)} />
          <button className="button secondary compact" disabled={Boolean(busy) || !retention || Number(retention) === settings.backup_retention}>{t('save')}</button></div>
      </form>
      {backups.loading && <Loading />}
      <ErrorText error={backups.error} onRetry={backups.refresh} />
      {!backups.loading && !backups.error && !backups.value?.length && <p className="list-empty">{t('backupEmpty')}</p>}
      {backups.value?.map((item) => <div className="setting-row wrap" key={item.name}>
        <span className="setting-row-text"><strong>{item.name}</strong><small>{date(item.modified_at)}{typeof item.size === 'number' && ` · ${new Intl.NumberFormat(language, { maximumFractionDigits: 1 }).format(item.size / 1024)} KB`}</small></span>
        <button className="button secondary compact" disabled={Boolean(busy)} onClick={() => void restore(item.name)}><ArchiveRestore size={15} />{t('restore')}</button>
      </div>)}
    </section>
    <section className="settings-card">
      <h2><Keyboard size={18} />{t('shortcuts')}</h2>
      {workspaceShortcuts.map(([letter, label]) =>
        <div className="setting-row" key={letter}><span>{t(label)}</span><span className="key-combo"><kbd>{key}</kbd><kbd>{letter}</kbd></span></div>)}
    </section>
  </main></div>;
}

function validInteger(value: number, max: number) {
  return Number.isInteger(value) && value >= 1 && value <= max;
}

function PerformanceSettings({ settings, disabled, onSave }: {
  settings: UserSettings; disabled: boolean; onSave: (patch: UserSettings) => void;
}) {
  const { t } = useLanguage();
  const storedMode = settings.performance_mode;
  const savedMode = storedMode && performanceModes.includes(storedMode) ? storedMode : 'balanced';
  const [mode, setMode] = useState<PerformanceMode>(savedMode);
  const [threads, setThreads] = useState(String(settings.inference_threads ?? 3));
  const [batch, setBatch] = useState(String(settings.embedding_batch_size ?? 4));
  useEffect(() => {
    setMode(savedMode);
    setThreads(String(settings.inference_threads ?? 3));
    setBatch(String(settings.embedding_batch_size ?? 4));
  }, [savedMode, settings.inference_threads, settings.embedding_batch_size]);

  const inferenceThreads = Number(threads);
  const embeddingBatchSize = Number(batch);
  const custom = mode === 'custom';
  const valid = !custom || (validInteger(inferenceThreads, 16) && validInteger(embeddingBatchSize, 8));
  const changed = savedMode !== mode || (custom && (settings.inference_threads !== inferenceThreads || settings.embedding_batch_size !== embeddingBatchSize));

  return <section className="settings-card" aria-labelledby="performance-heading">
    <h2 id="performance-heading"><Gauge size={18} />{t('performanceMode')}</h2>
    <form onSubmit={(event) => {
      event.preventDefault();
      if (!valid || !changed || disabled) return;
      onSave(custom ? {
        performance_mode: mode,
        inference_threads: inferenceThreads,
        embedding_batch_size: embeddingBatchSize,
      } : { performance_mode: mode });
    }}>
      <label className="setting-row">
        <span>{t('performanceMode')}</span>
        <select value={mode} disabled={disabled} onChange={(event) => setMode(event.target.value as PerformanceMode)}>
          {performanceModes.map((preset) => <option key={preset} value={preset}>{t(preset)}</option>)}
        </select>
      </label>
      {custom && <>
        <label className="setting-row">
          <span>{t('inferenceThreads')}</span>
          <input type="number" className="number-input" min={1} max={16} step={1} required value={threads} disabled={disabled}
            onChange={(event) => setThreads(event.target.value)} />
        </label>
        <label className="setting-row">
          <span>{t('embeddingBatchSize')}</span>
          <input type="number" className="number-input" min={1} max={8} step={1} required value={batch} disabled={disabled}
            onChange={(event) => setBatch(event.target.value)} />
        </label>
      </>}
      <div className="setting-row wrap"><p>{t('performanceApplies')}</p>
        <button className="button secondary compact" disabled={disabled || !valid || !changed}>{t('save')}</button>
      </div>
    </form>
  </section>;
}

let modelRequest: Promise<unknown> | undefined;

export function Mcp({ projects }: { projects: Project[] }) {
  const { t } = useLanguage();
  const { notice } = useActions();
  const [client, setClient] = useState<Client>('Codex');
  const [transport, setTransport] = useState<Transport>('stdio');
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const read = useCallback(() => dispatch('get_mcp_status', {}), []);
  const mcp = useResource(read);
  const status = mcp.value;
  const effective = transport === 'stdio' && !status?.bridge ? 'http' : transport;
  const configAvailable = Boolean(status && (effective === 'stdio' ? status.bridge : status.url && status.token && status.enabled));
  const setScope = async (projectId: string | null) => {
    setPending(true);
    setError('');
    try {
      await dispatch('set_mcp_access', { project_id: projectId });
      mcp.setValue((previous) => previous ? { ...previous, project_id: projectId } : previous);
      notice(t('saved'));
    } catch (reason) { setError(errorMessage(reason)); } finally { setPending(false); }
  };
  const copyConfig = async () => {
    if (!status || !configAvailable) return;
    try {
      await copyText(mcpConfig(client, effective, status));
      notice(t('copied'));
    } catch (reason) { setError(errorMessage(reason)); }
  };
  return <div className="page-scroll"><main className="settings-page content-container">
    <header className="page-heading"><div><h1>{t('mcp')}</h1><p>{t('mcpIntro')}</p></div><Plug size={24} className="heading-icon" /></header>
    {mcp.loading && <Loading />}
    <ErrorText error={mcp.error || error} onRetry={mcp.error ? mcp.refresh : undefined} />
    {status && <>
      <section className="settings-card">
        <h2><Plug size={18} />{t('mcp')}</h2>
        <div className="setting-row"><span>Streamable HTTP</span><span className={`chip ${status.enabled ? 'success-chip' : 'neutral'}`}>{t(status.enabled ? 'connected' : 'disconnected')}</span></div>
        {status.url && <div className="setting-row wrap"><span>URL</span><code>{status.url}</code></div>}
        {status.bridge && <div className="setting-row wrap"><span>{t('bridge')}</span><code>{status.bridge}</code></div>}
      </section>
      <section className="settings-card">
        <h2>{t('scope')}</h2>
        <div className="setting-row"><span>{t('scope')}</span>
          <select value={status.project_id ?? ''} aria-label={t('scope')} disabled={pending} onChange={(event) => void setScope(event.target.value || null)}>
            <option value="">{t('allProjects')}</option>
            {projects.map((project) => <option key={project.id} value={project.id}>{project.name}</option>)}
          </select>
        </div>
      </section>
      {configAvailable && <section className="settings-card">
        <h2>{t('mcpConfig')}</h2>
        <div className="setting-row wrap">
          <div className="segmented" role="group" aria-label={t('mcpConfig')}>{(['Codex', 'Claude Code', 'Cursor'] as const).map((item) =>
            <button key={item} aria-pressed={client === item} onClick={() => setClient(item)}>{item}</button>)}</div>
          <select aria-label={t('transport')} value={effective} onChange={(event) => setTransport(event.target.value as Transport)}>
            {status.bridge && <option value="stdio">stdio</option>}{status.enabled && status.url && status.token && <option value="http">Streamable HTTP</option>}
          </select>
        </div>
        <div className="setting-row wrap"><code>{clientFiles[client]}</code><button className="button secondary compact" onClick={() => void copyConfig()}><Copy size={15} />{t('copy')}</button></div>
        {effective === 'http' && <p className="config-hint">{t('mcpTokenHint')}</p>}
        <pre className="config-code">{mcpConfig(client, effective, status, true)}</pre>
      </section>}
      <OAuthSettings />
    </>}
  </main></div>;
}
