import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { ChatTarget } from './api';
import type { Route } from './navigation';
import { persistWorkspace, readWorkspace, TabSession } from './tabSession';

const defaultTabLimit = 10;
export const workspaceShortcuts = [
  ['K', 'keyboardSearch'], ['N', 'keyboardNew'], ['S', 'keyboardSave'], ['T', 'newTab'], ['W', 'closeTab'],
] as const;

export function tabLimit(value?: number) {
  return value && Number.isSafeInteger(value) && value > 0 ? value : defaultTabLimit;
}

export type WorkspaceTab = {
  id: number;
  session: TabSession;
  projectId?: string;
  route: Route;
  destination?: string;
  chatTarget?: ChatTarget;
  documentTitle?: string;
  documentId?: string;
  dirty?: boolean;
};

export function useWorkspaceTabs() {
  const [initial] = useState(readWorkspace);
  const [tabs, setTabs] = useState(initial.tabs);
  const [activeId, select] = useState(initial.activeId);
  const nextId = useRef(initial.tabs.length + 1);
  useLayoutEffect(() => {
    let timer: number | undefined;
    const save = () => {
      window.clearTimeout(timer);
      timer = undefined;
      persistWorkspace(tabs, activeId);
    };
    const schedule = () => { timer ??= window.setTimeout(save, 100); };
    for (const tab of tabs) tab.session.changed = schedule;
    save();
    window.addEventListener('pagehide', save);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('pagehide', save);
      for (const tab of tabs) tab.session.changed = undefined;
    };
  }, [tabs, activeId]);
  const active = tabs.find(tab => tab.id === activeId) ?? tabs[0];
  const dirty = tabs.some(tab => tab.dirty);

  useEffect(() => {
    if (!dirty) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [dirty]);

  const update = useCallback((id: number, patch: Partial<WorkspaceTab>) => {
    setTabs(previous => previous.map(tab => tab.id === id ? { ...tab, ...patch } : tab));
  }, []);

  const replace = (route: Route, destination?: string, projectId = active.projectId, chatTarget?: ChatTarget) => {
    setTabs(previous => previous.map(tab => tab.id === activeId ? { id: activeId, projectId, route, destination, chatTarget, session: new TabSession({ record: route === 'graph' ? undefined : destination }) } : tab));
  };

  const insert = (route: Route, destination?: string) => {
    const tab = { id: nextId.current++, route, destination, projectId: active.projectId, session: new TabSession({ record: destination }) };
    setTabs(previous => {
      const position = previous.findIndex(item => item.id === activeId) + 1;
      return [...previous.slice(0, position), tab, ...previous.slice(position)];
    });
    select(tab.id);
  };

  const close = (id: number) => {
    if (tabs.length === 1) return;
    const index = tabs.findIndex(tab => tab.id === id);
    if (index < 0) return;
    if (activeId === id) select((tabs[index - 1] ?? tabs[index + 1]).id);
    setTabs(previous => previous.filter(tab => tab.id !== id));
  };

  return { tabs, setTabs, active, select, update, replace, insert, close };
}
