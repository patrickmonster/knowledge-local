import { useContext, useLayoutEffect, useMemo, useRef, type ReactNode } from 'react';
import { Plus, X } from 'lucide-react';
import { useLanguage } from '../i18n';
import { isMenuRoute, menuKind, MenusContext } from '../menus';
import { customIcons, icons } from '../navigation';
import type { WorkspaceTab } from '../workspaceTabs';
import { ActionsContext, useActions } from './ui';
import { TabSessionContext } from '../tabSession';
import './workspaceTabs.css';

export function WorkspaceTabs({ tabs, activeId, limit, select, close, add }: {
  tabs: WorkspaceTab[]; activeId: number; limit: number;
  select: (id: number) => void; close: (tab: WorkspaceTab) => void; add: () => void;
}) {
  const { t, known } = useLanguage();
  const menus = useContext(MenusContext);
  const list = useRef<HTMLDivElement>(null);
  const activeTitle = tabs.find(tab => tab.id === activeId)?.documentTitle;
  useLayoutEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.parentElement?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }, [activeId, activeTitle, tabs.length]);

  return <div className="workspace-tabs">
    <div className="workspace-tab-list" ref={list} role="tablist" aria-label={t('workspaceTabs')}>
      {tabs.map((tab, index) => {
        const active = tab.id === activeId;
        const menu = menus.find(item => menuKind(item) === tab.route);
        const Icon = isMenuRoute(tab.route) ? (menu && customIcons[menu.icon]) || customIcons.folder : icons[tab.route];
        const title = tab.documentTitle || known(tab.route);
        return <div key={tab.id} className="workspace-tab" data-active={active} role="presentation">
          <button role="tab" id={`tab-${tab.id}`} aria-controls={`panel-${tab.id}`} aria-selected={active}
            title={title} tabIndex={active ? 0 : -1} onClick={() => select(tab.id)}
            onKeyDown={event => {
              if (event.key === 'Delete') { close(tab); return; }
              const next = { ArrowLeft: index - 1, ArrowRight: index + 1, Home: 0, End: tabs.length - 1 }[event.key];
              if (next === undefined) return;
              event.preventDefault();
              const target = tabs[(next + tabs.length) % tabs.length];
              select(target.id);
              document.getElementById(`tab-${target.id}`)?.focus();
            }}>
            <Icon size={14} /><span>{title}</span>{tab.dirty && <i title={t('dirty')} />}
          </button>
          {tabs.length > 1 && <button className="icon-button small" aria-label={`${t('closeTab')} · ${title}`} title={t('closeTab')}
            onClick={() => close(tab)}><X size={13} /></button>}
        </div>;
      })}
    </div>
    <button className="icon-button small" aria-label={t('newTab')} title={t('newTab')} onClick={add}><Plus size={16} /></button>
    <span className="workspace-tab-count" title={t('tabLimit')}>{tabs.length} / {limit}</span>
  </div>;
}

export function TabPanel({ tab, active, update, children }: {
  tab: WorkspaceTab; active: boolean; update: (id: number, patch: Partial<WorkspaceTab>) => void; children: ReactNode;
}) {
  const { id } = tab;
  const actions = useActions();
  const callbacks = useMemo(() => ({
    registerDirty: (dirty: boolean) => update(id, { dirty }),
    reportDocument: (documentId?: string, documentTitle?: string) => update(id, { documentId, documentTitle }),
  }), [id, update]);
  const value = useMemo(() => ({ ...actions, ...callbacks, active }), [actions, callbacks, active]);
  return <ActionsContext.Provider value={value}>
    <div className="view-root" role="tabpanel" id={`panel-${id}`} aria-labelledby={`tab-${id}`} inert={!active}
      aria-hidden={!active} hidden={!active && tab.route !== 'graph'}>
      <TabSessionContext.Provider value={tab.session}>{children}</TabSessionContext.Provider>
    </div>
  </ActionsContext.Provider>;
}
