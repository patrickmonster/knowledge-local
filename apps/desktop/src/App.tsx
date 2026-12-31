import { clearChatJobs } from './features/chatJobs';
import { Fragment, lazy, Suspense, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { ArrowRight, Check, ChevronDown, ChevronRight, CircleHelp, FileText, FolderOpen, FolderPlus, Layers3, Menu, Pencil, Plus, ScanSearch, Trash2, X } from 'lucide-react';
import { dispatch, errorMessage, type ChatHit, type IndexStatus, type Approval, type Project, type Settings as UserSettings } from './api';
import { ActionsContext, ChangesContext, Confirmation, ErrorText, Loading, Modal, useWorkspaceKey, type WorkspaceActions } from './components/ui';
import { UpdateProgress, useUpdates } from './features/Updates';
import { Dashboard } from './features/Dashboard';
import { Documents } from './features/Documents';
import { LibraryEntries } from './features/LibraryEntries';
import { Entries } from './features/Entries';
import { MenuEditor } from './features/MenuEditor';
import { ApprovalDialog } from './features/OAuth';
import { ProjectName } from './features/ProjectName';
import { Search } from './features/Search';
import { AiChat } from './features/AiChat';
import { Mcp, Settings } from './features/Settings';
import { LanguageContext, useLanguage } from './i18n';
import { MenusContext, isMenuRoute, menuKind, readMenus, type CustomMenu } from './menus';
import { customIcons, footerRoutes, icons, initialRoute, isEntryRoute, navGroups, type Route, type StaticRoute } from './navigation';

const GraphView = lazy(() => import('./features/Graph'));

function storageGet(name: string) {
  try { return localStorage.getItem(`knowledge.${name}`) ?? undefined; } catch { return undefined; }
}

function storageSet(name: string, value?: string) {
  try {
    if (value) localStorage.setItem(`knowledge.${name}`, value);
    else localStorage.removeItem(`knowledge.${name}`);
  } catch {
    // 로컬 저장이 불가능해도 현재 세션에서 전환한 화면을 사용할 수 있다.
  }
}

function useSystemDark() {
  const [dark, setDark] = useState(() => window.matchMedia('(prefers-color-scheme: dark)').matches);
  useEffect(() => {
    const preference = window.matchMedia('(prefers-color-scheme: dark)');
    const changed = (event: MediaQueryListEvent) => setDark(event.matches);
    preference.addEventListener('change', changed);
    return () => preference.removeEventListener('change', changed);
  }, []);
  return dark;
}

export function App() {
  const [settings, setSettings] = useState<UserSettings>({});
  const darkPreference = useSystemDark();
  const dark = settings.theme === 'dark' || (settings.theme !== 'light' && darkPreference);
  useEffect(() => {
    document.documentElement.lang = settings.language === 'en' ? 'en' : 'ko';
    document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  }, [dark, settings.language]);
  return <LanguageContext.Provider value={settings.language === 'en' ? 'en' : 'ko'}>
    <MenusContext.Provider value={readMenus(settings.custom_menus)}>
      <Workspace dark={dark} settings={settings} setSettings={setSettings} />
    </MenusContext.Provider>
  </LanguageContext.Provider>;
}

function Workspace({ dark, settings, setSettings }: {
  dark: boolean; settings: UserSettings; setSettings: (settings: UserSettings) => void;
}) {
  const { t, known } = useLanguage();
  const menus = useContext(MenusContext);
  const [changes, setChanges] = useState(0);
  const [approvals, setApprovals] = useState<Approval[]>([]);
  const updates = useUpdates();
  const [renaming, setRenaming] = useState(false);
  const [menuEditor, setMenuEditor] = useState<{ menu?: CustomMenu }>();
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectId, setProjectId] = useState(() => storageGet('project'));
  const [route, setRoute] = useState<Route>(initialRoute);
  const [recordId, setRecordId] = useState<string>();
  const [chatTarget, setChatTarget] = useState<ChatHit>();
  const [nodeId, setNodeId] = useState<string>();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [choosing, setChoosing] = useState(false);
  const [navigation, setNavigation] = useState(false);
  const [shortcuts, setShortcuts] = useState(false);
  const [searchFocus, setSearchFocus] = useState(0);
  const [dataVersion, setDataVersion] = useState(0);
  const [indexData, setIndexData] = useState<Record<string, IndexStatus | null>>({});
  const [indexError, setIndexError] = useState<Record<string, string>>({});
  const [indexing, setIndexing] = useState<string[]>([]);
  const [confirmation, setConfirmation] = useState<Parameters<WorkspaceActions['confirm']>[0]>();
  const [toast, setToast] = useState<{ message: string; error: boolean }>();
  const resolveConfirm = useRef<((value: boolean) => void) | undefined>(undefined);
  const dirty = useRef(false);
  const project = projects.find((item) => item.id === projectId);
  const currentIndex = projectId ? indexData[projectId] : undefined;
  const activeIndexError = projectId ? indexError[projectId] ?? '' : '';
  const isIndexing = projectId !== undefined && (indexing.includes(projectId) || ['indexing', 'queued', 'running'].includes(currentIndex?.state ?? currentIndex?.status ?? ''));

  const confirm = useCallback<WorkspaceActions['confirm']>((options) => new Promise((resolve) => {
    resolveConfirm.current?.(false);
    resolveConfirm.current = resolve;
    setConfirmation(options);
  }), []);
  const closeConfirm = (value: boolean) => {
    resolveConfirm.current?.(value);
    resolveConfirm.current = undefined;
    setConfirmation(undefined);
  };
  const notice = useCallback<WorkspaceActions['notice']>((message, error = false) => setToast({ message, error }), []);
  const registerDirty = useCallback<WorkspaceActions['registerDirty']>((value) => { dirty.current = value; }, []);
  const actions = useMemo(() => ({ confirm, notice, registerDirty }), [confirm, notice, registerDirty]);
  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(undefined), 4500);
    return () => window.clearTimeout(timer);
  }, [toast]);
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => { if (dirty.current) event.preventDefault(); };
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, []);

  const refreshProjects = useCallback(async () => {
    setError('');
    setLoading(true);
    try {
      const results = await Promise.allSettled([dispatch('list_projects', {}), dispatch('get_settings', {})]);
      if (results[1].status === 'fulfilled') setSettings(results[1].value ?? {});
      if (results[0].status === 'rejected') throw results[0].reason;
      const records = results[0].value;
      const stored = storageGet('project');
      const active = records.find((record) => record.id === stored) ?? (records.length === 1 ? records[0] : undefined);
      setProjects(records);
      setProjectId(active?.id);
    } catch (reason) { setError(errorMessage(reason)); } finally { setLoading(false); }
  }, [setSettings]);

  useEffect(() => { void refreshProjects(); }, [refreshProjects]);
  useEffect(() => { storageSet('route', route); }, [route]);
  useEffect(() => { if (!loading) storageSet('project', projectId); }, [loading, projectId]);
  const trackIndex = useCallback(async (id: string) => {
    try {
      const status = await dispatch('get_index_status', { project_id: id });
      setIndexData((previous) => ({ ...previous, [id]: status && { ...previous[id], ...status } }));
      setIndexError((previous) => ({ ...previous, [id]: status?.error ?? '' }));
    } catch (reason) {
      setIndexError((previous) => ({ ...previous, [id]: errorMessage(reason) }));
    }
  }, []);
  useEffect(() => {
    if (!projectId || !project) return;
    void trackIndex(projectId);
    const timer = window.setInterval(() => void trackIndex(projectId), 3500);
    return () => window.clearInterval(timer);
  }, [project, projectId, trackIndex]);

  const guard = async () => !dirty.current || await confirm({ title: t('dirty'), action: t('discard'), danger: true });
  const navigate = async (view: Route, destination?: string) => {
    if (view === route && !destination) {
      if (view === 'search') setSearchFocus((value) => value + 1);
      setNavigation(false);
      return;
    }
    if (!await guard()) return;
    setChatTarget(undefined);
    setRoute(view);
    setRecordId(view === 'documents' || isMenuRoute(view) || isEntryRoute(view) ? destination : undefined);
    setNodeId(view === 'graph' ? destination : undefined);
    setNavigation(false);
  };

  const openChat = (hit: ChatHit) => {
    if (hit.project_id) setProjectId(hit.project_id);
    setChatTarget(hit);
    setRoute('aiChat');
    setNavigation(false);
  };
  useWorkspaceKey('k', () => void navigate('search'));
  const activate = async (id: string) => {
    if (id === projectId || !await guard()) return;
    setChatTarget(undefined);
    setProjectId(id);
    setRecordId(undefined);
    setNodeId(undefined);
    if (route === 'mcp' || route === 'settings') setRoute('dashboard');
  };
  const addProject = async () => {
    if (choosing || !await guard()) return;
    setChoosing(true);
    try {
      const result = await dispatch('choose_project', {});
      if (!result) return;
      setProjects((previous) => [...previous.filter((item) => item.id !== result.id), result]);
      setProjectId(result.id);
      setRecordId(undefined);
      setNodeId(undefined);
      setNavigation(false);
    } catch (reason) { notice(errorMessage(reason), true); } finally { setChoosing(false); }
  };
  const indexProject = async () => {
    if (!projectId || isIndexing) return;
    const id = projectId;
    setIndexing((previous) => [...previous, id]);
    setIndexError((previous) => ({ ...previous, [id]: '' }));
    try {
      const refreshed = await dispatch('index_project', { project_id: id });
      setIndexData((previous) => ({ ...previous, [id]: { ...previous[id], ...refreshed } }));
      if (!['indexing', 'queued', 'running'].includes(refreshed.state ?? refreshed.status ?? '')) notice(t('indexDone'));
    } catch (reason) {
      const message = errorMessage(reason);
      setIndexError((previous) => ({ ...previous, [id]: message }));
      notice(message, true);
    } finally {
      setIndexing((previous) => previous.filter((item) => item !== id));
    }
  };
  const controlIndex = async (op: 'pause_index' | 'cancel_index' | 'resume_index') => {
    if (!projectId) return;
    try {
      const status = await dispatch(op, { project_id: projectId });
      setIndexData((previous) => ({ ...previous, [projectId]: { ...previous[projectId], ...status } }));
      void trackIndex(projectId);
    } catch (reason) { notice(errorMessage(reason), true); }
  };
  const restoreApp = async () => {
    setRecordId(undefined);
    setNodeId(undefined);
    setIndexData({});
    setDataVersion((value) => value + 1);
    await refreshProjects();
  };
  const activeMenu = menus.find((menu) => menuKind(menu) === route);
  useEffect(() => { if (!loading && isMenuRoute(route) && !activeMenu) setRoute('documents'); }, [activeMenu, loading, route]);
  const reloadMenus = async () => {
    const saved = await dispatch('get_settings', {});
    setSettings({ ...settings, ...saved, custom_menus: saved.custom_menus ?? [] });
  };
  const saveMenu = async (menu: CustomMenu) => {
    const exists = menus.some((item) => item.id === menu.id);
    await dispatch('save_menu', menu);
    await reloadMenus();
    setMenuEditor(undefined);
    notice(t('saved'));
    if (!exists) await navigate(menuKind(menu));
  };
  const deleteMenu = async (menu: CustomMenu) => {
    if (!await confirm({ title: t('menuDeleteConfirm'), description: `${menu.name} · ${t('menuDeleteHint')}`, action: t('delete'), danger: true })) return;
    if (!await guard()) return;
    try {
      await dispatch('delete_menu', { id: menu.id });
      await reloadMenus();
      setRoute('documents');
      notice(t('deleted'));
    } catch (reason) { notice(errorMessage(reason), true); }
  };
  // 화면을 비우지 않고 에이전트가 바꾼 프로젝트와 메뉴를 다시 읽는다.
  const syncAgentChanges = useRef<() => Promise<void>>(undefined);
  useEffect(() => {
    syncAgentChanges.current = async () => {
      const records = await dispatch('list_projects', {});
      setProjects(records);
      if (projectId && !records.some((item) => item.id === projectId)) setProjectId(undefined);
      await reloadMenus();
    };
  });
  useEffect(() => {
    let seen: number | undefined;
    const poll = async () => {
      try {
        const activity = await dispatch('get_activity', {});
        setApprovals(activity.approvals);
        if (seen !== undefined && seen !== activity.changes) {
          await syncAgentChanges.current?.();
          setChanges(activity.changes);
        }
        seen = activity.changes;
      } catch {
        // 다음 주기에 다시 확인한다.
      }
    };
    void poll();
    const timer = window.setInterval(() => void poll(), 2500);
    return () => window.clearInterval(timer);
  }, []);
  const renameProject = async (name: string) => {
    const saved = await dispatch('update_project', { project_id: projectId!, name });
    setProjects((previous) => previous.map((item) => item.id === saved.id ? saved : item));
    setRenaming(false);
    notice(t('saved'));
  };
  const removeProject = async () => {
    if (!project || !await confirm({ title: t('projectRemoveConfirm'), description: `${project.name} · ${t('projectRemoveHint')}`, action: t('delete'), danger: true })) return;
    try {
      clearChatJobs(project.id);
      await dispatch('delete_project', { project_id: project.id });
      dirty.current = false;
      setRecordId(undefined);
      setNodeId(undefined);
      await refreshProjects();
      notice(t('deleted'));
    } catch (reason) { notice(errorMessage(reason), true); }
  };
  const liveKey = `${dataVersion}:${projectId ?? 'local'}`;
  const shortcut = /Mac/i.test(navigator.platform) ? '⌘' : 'Ctrl';
  const displayError = /__TAURI|reading ['"]invoke|undefined is not an object/i.test(error) ? t('desktopOnly') : error;

  return <ChangesContext.Provider value={changes}><ActionsContext.Provider value={actions}>
    <div className="app-shell">
      {navigation && <button className="nav-scrim" aria-label={t('close')} onClick={() => setNavigation(false)} />}
      <aside className={`sidebar ${navigation ? 'sidebar-open' : ''}`} aria-label={t('mainNavigation')}>
        <div className="brand"><span className="brand-mark"><Layers3 size={19} strokeWidth={2.15} /></span><strong>{t('app')}</strong></div>
        <ProjectMenu projects={projects} active={project} choosing={choosing} activate={(id) => void activate(id)} add={() => void addProject()} rename={() => setRenaming(true)} remove={() => void removeProject()} />
        <nav className="nav-scroll">
          {navGroups.map((group) => <Fragment key={group.name}>
            <div className="nav-group"><h2>{t(group.name)}</h2>
              {group.routes.map((item) => <NavItem route={item} selected={route === item} key={item} navigate={() => void navigate(item)} />)}
            </div>
            {group.name === 'workspace' && (
              <div className="nav-group">
                <div className="nav-group-head"><h2>{t('myMenus')}</h2>
                  <button className="icon-button small" title={t('menuAdd')} aria-label={t('menuAdd')} disabled={loading} onClick={() => setMenuEditor({})}><Plus size={14} /></button></div>
                {menus.map((menu) => {
                  const Icon = customIcons[menu.icon] ?? customIcons.folder;
                  const kind = menuKind(menu);
                  return <button className="nav-item" key={menu.id} aria-current={route === kind ? 'page' : undefined} onClick={() => void navigate(kind)}><Icon size={16} strokeWidth={1.8} /><span>{menu.name}</span></button>;
                })}
              </div>
            )}
          </Fragment>)}
        </nav>
        <div className="nav-footer">
          {updates.available && route !== 'settings' && <button className="button primary" onClick={() => void navigate('settings')}>{t('updateAvailable')} · v{updates.available}</button>}
          {footerRoutes.map((item) => <NavItem route={item} selected={route === item} key={item} navigate={() => void navigate(item)} />)}
          <div className="local-indicator" title={t('localHint')}><i />{t('local')}</div>
        </div>
      </aside>
      <div className="main-pane">
        <header className="topbar">
          <button className="icon-button hamburger" aria-label={t('toggleNavigation')} aria-expanded={navigation} onClick={() => setNavigation(!navigation)}><Menu size={19} /></button>
          <div className="breadcrumbs">{project ? <><FolderOpen size={16} /><span>{project.name}</span></> : <><Layers3 size={16} /><span>{t('workspace')}</span></>}
            <ChevronRight size={14} /><strong>{known(route)}</strong></div>
          <div className="top-actions">
            {activeMenu && <>
              <button className="icon-button" title={t('menuEdit')} aria-label={t('menuEdit')} onClick={() => setMenuEditor({ menu: activeMenu })}><Pencil size={15} /></button>
              <button className="icon-button" title={t('menuDelete')} aria-label={t('menuDelete')} onClick={() => void deleteMenu(activeMenu)}><Trash2 size={15} /></button>
            </>}
            <button className="global-search" onClick={() => void navigate('search')}><ScanSearch size={15} /><span>{t('search')}</span><kbd>{shortcut} K</kbd></button>
            <button className="icon-button help-button" title={t('shortcuts')} aria-label={t('shortcuts')} onClick={() => setShortcuts(true)}><CircleHelp size={17} /></button>
          </div>
        </header>
        <div className="view-root">
          {route === 'settings' ? <Settings updates={updates} settings={settings} onSettings={setSettings} onRestore={restoreApp} />
            : route === 'search' ? <Search key={liveKey} focusKey={searchFocus} projectId={project?.id ?? ''} openChat={openChat} openDocument={(id) => void navigate('documents', id)} openGraph={(id) => void navigate('graph', id)} openSettings={() => void navigate('settings')} />
            : route === 'aiChat' ? <AiChat openFile={file => void navigate(file.kind === 'document' ? 'documents' : file.kind, file.id)} key={project?.id} target={chatTarget} project={project} settings={() => void navigate('settings')} />
            : route === 'mcp' ? <Mcp projects={projects} />
              : !project ? <div className="no-project-view">
                {loading ? <Loading /> : <Welcome projects={projects} choosing={choosing} add={() => void addProject()} activate={(id) => void activate(id)} />}
                <ErrorText error={displayError} onRetry={() => void refreshProjects()} />
              </div>
                : route === 'dashboard' ? <Dashboard key={liveKey} project={project} index={currentIndex} indexing={isIndexing} indexError={activeIndexError} onImport={() => { setDataVersion((value) => value + 1); void trackIndex(project.id); }}
                  runIndex={() => void indexProject()} controlIndex={controlIndex} openDocument={(id) => void navigate('documents', id)} openDecision={(id) => void navigate('decision', id)} openGraph={() => void navigate('graph')} openDocuments={() => void navigate('documents')} />
                  : route === 'documents' || route === 'wiki' || isMenuRoute(route) ? <Documents key={`${liveKey}:${route}:${recordId ?? ''}`} projectId={project.id} wiki={route === 'wiki'} menu={activeMenu} openId={recordId} />
                      : route === 'graph' ? <Suspense fallback={<Loading />}><GraphView key={`${liveKey}:${nodeId ?? ''}`} projectId={project.id} startNode={nodeId} indexProject={() => void indexProject()} isIndexing={isIndexing} dark={dark} indexRevision={currentIndex?.updated_at ?? currentIndex?.indexed_at} openDocument={(id) => void navigate('documents', id)} onImport={() => void trackIndex(project.id)} /></Suspense>
                        : (route === 'rule' || route === 'prompt') ? <LibraryEntries key={`${liveKey}:${route}:${recordId ?? ''}`} projectId={project.id} kind={route} openId={recordId} />
                        : isEntryRoute(route) && <Entries key={`${liveKey}:${route}:${recordId ?? ''}`} projectId={project.id} kind={route} openId={recordId} openRelated={(target, id) => void navigate(target, id)} />}
        </div>
      </div>
      {updates.phase === 'installing' && <UpdateProgress />}
      {shortcuts && <Modal title={t('shortcuts')} onClose={() => setShortcuts(false)}>
        {([['K', 'keyboardSearch'], ['N', 'keyboardNew'], ['S', 'keyboardSave']] as const).map(([key, label]) =>
          <div className="setting-row" key={key}><span>{t(label)}</span><span className="key-combo"><kbd>{shortcut}</kbd><kbd>{key}</kbd></span></div>)}
      </Modal>}
      {renaming && project && <ProjectName project={project} onSave={renameProject} onClose={() => setRenaming(false)} />}
      {approvals[0] && <ApprovalDialog key={approvals[0].id} request={approvals[0]} onDone={() => setApprovals((previous) => previous.slice(1))} />}
      {menuEditor && <MenuEditor menu={menuEditor.menu} menus={menus} onSave={saveMenu} onClose={() => setMenuEditor(undefined)} />}
      {confirmation && <Confirmation options={confirmation} resolve={closeConfirm} />}
      {toast && <div className={`toast ${toast.error ? 'toast-error' : ''}`} role={toast.error ? 'alert' : 'status'}>
        {toast.error ? <X size={17} /> : <Check size={17} />}<span>{toast.message}</span>
        <button className="icon-button small" title={t('close')} aria-label={t('close')} onClick={() => setToast(undefined)}><X size={14} /></button>
      </div>}
    </div>
  </ActionsContext.Provider></ChangesContext.Provider>;
}

function NavItem({ route, selected, navigate }: { route: StaticRoute; selected: boolean; navigate: () => void }) {
  const { t } = useLanguage();
  const Icon = icons[route];
  return <button className="nav-item" aria-current={selected ? 'page' : undefined} onClick={navigate}><Icon size={16} strokeWidth={1.8} /><span>{t(route)}</span></button>;
}

function ProjectMenu({ projects, active, choosing, activate, add, rename, remove }: {
  projects: Project[]; active?: Project; choosing: boolean; activate: (id: string) => void; add: () => void; rename: () => void; remove: () => void;
}) {
  const { t } = useLanguage();
  const [open, setOpen] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => { if (!menu.current?.contains(event.target as Node)) setOpen(false); };
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { setOpen(false); trigger.current?.focus(); }
    };
    document.addEventListener('pointerdown', outside);
    window.addEventListener('keydown', escape);
    return () => { document.removeEventListener('pointerdown', outside); window.removeEventListener('keydown', escape); };
  }, [open]);
  return <div className="project-menu" ref={menu}>
    <button ref={trigger} className="project-trigger" onClick={() => setOpen(!open)} aria-expanded={open}>
      <span className="project-avatar"><FolderOpen size={17} /></span>
      <span className="project-label"><small>{t('projects')}</small><strong>{active?.name ?? t('projectPick')}</strong></span>
      <ChevronDown size={14} className="project-chevron" />
    </button>
    {open && <div className="project-popover">
      {projects.map((project) => <button className="project-option" key={project.id} onClick={() => { setOpen(false); activate(project.id); }}>
        <FolderOpen size={15} /><span><strong>{project.name}</strong><small>{project.path}</small></span>{active?.id === project.id && <Check size={15} />}
      </button>)}
      <button className="project-option add-project" disabled={choosing} onClick={() => { setOpen(false); add(); }}><Plus size={15} />{t('projectAdd')}</button>
      {active && <>
        <button className="project-option" onClick={() => { setOpen(false); rename(); }}><Pencil size={15} />{t('projectRename')}</button>
        <button className="project-option" onClick={() => { setOpen(false); remove(); }}><Trash2 size={15} />{t('projectRemove')}</button>
      </>}
    </div>}
  </div>;
}

function Welcome({ projects, choosing, add, activate }: {
  projects: Project[]; choosing: boolean; add: () => void; activate: (id: string) => void;
}) {
  const { t } = useLanguage();
  return <div className="welcome">
    <div className="welcome-graphic" aria-hidden="true">
      <div className="graphic-orbit orbit-one" /><div className="graphic-orbit orbit-two" />
      <div className="graphic-sheet graphic-sheet-back" />
      <div className="graphic-sheet graphic-sheet-front"><div className="graphic-file"><FileText size={24} strokeWidth={1.55} /></div><i /><i /><i /></div>
      <div className="graphic-float"><FolderOpen size={24} strokeWidth={1.65} /></div>
      <span className="graphic-dot dot-one" /><span className="graphic-dot dot-two" /><span className="graphic-dot dot-three" />
    </div>
    <h1>{t(projects.length ? 'projectPick' : 'projectPrompt')}</h1>
    <p>{t('projectIntro')}</p>
    {projects.length > 0 && <div className="welcome-projects">
      {projects.map((project) => <button className="project-option" key={project.id} onClick={() => activate(project.id)}>
        <FolderOpen size={16} /><span><strong>{project.name}</strong><small>{project.path}</small></span><ChevronRight size={15} />
      </button>)}
    </div>}
    <button className="button primary welcome-button" disabled={choosing} onClick={add}>
      <FolderPlus size={17} />{t(choosing ? 'loading' : 'projectChoose')}<ArrowRight size={16} />
    </button>
    <div className="welcome-foot"><i />{t('localHint')}</div>
  </div>;
}
