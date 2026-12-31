import { createContext, useContext } from 'react';
import { isMenuRoute } from './menus';
import { icons, initialRoute, type Route } from './navigation';
import type { WorkspaceTab } from './workspaceTabs';

export type GraphFilters = {
  view: 'code' | 'documents' | 'concepts' | 'vectors';
  search: string; query: string; center?: string; selected?: string; depth: number;
  scope: string; edgeKind: string; suggest: boolean; isolated: boolean; expanded: boolean;
};
type Point = { x: number; y: number };
export type GraphViewport = { zoom: number; pan: Point; positions: Record<string, Point> };
export type TabSnapshot = {
  record?: string;
  chatId?: string;
  graph?: GraphFilters;
  viewport?: GraphViewport;
  vector?: { dimensions: number; angle: number; selection: string };
  todoView?: 'list' | 'board' | 'timeline' | 'chats' | 'completed';
};

const key = 'knowledge.workspace.v1';
const string = (value: unknown) => typeof value === 'string' ? value : undefined;
const point = (value: Point) => Number.isFinite(value?.x) && Number.isFinite(value?.y);

function readSnapshot(data: TabSnapshot): TabSnapshot {
  const result: TabSnapshot = { record: string(data?.record), chatId: string(data?.chatId) };
  if (['list', 'board', 'timeline', 'chats', 'completed'].includes(data?.todoView ?? '')) result.todoView = data.todoView;
  const graph = data?.graph;
  if (graph && ['code', 'documents', 'concepts', 'vectors'].includes(graph.view)) {
    result.graph = {
      view: graph.view, search: string(graph.search) ?? '', query: string(graph.query) ?? '',
      center: string(graph.center), selected: string(graph.selected),
      depth: [1, 2, 3, 4].includes(graph.depth) ? graph.depth : 2,
      scope: string(graph.scope) ?? '', edgeKind: string(graph.edgeKind) ?? '',
      suggest: graph.suggest === true, isolated: graph.isolated === true, expanded: graph.expanded === true,
    };
    const camera = data.viewport;
    if (camera && Number.isFinite(camera.zoom) && point(camera.pan) && camera.positions &&
        Object.values(camera.positions).every(point)) result.viewport = camera;
    const vector = data.vector;
    if (vector && [2, 3].includes(vector.dimensions) && Number.isFinite(vector.angle)) {
      result.vector = { dimensions: vector.dimensions, angle: vector.angle, selection: string(vector.selection) ?? '' };
    }
  }
  return result;
}

// 화면 데이터와 미저장 초안은 제외하고, 다시 열 때 필요한 식별자와 보기 설정만 기록한다.
export class TabSession {
  constructor(public snapshot: TabSnapshot = {}) {}
  changed?: () => void;
  remember = (patch: TabSnapshot) => {
    this.snapshot = { ...this.snapshot, ...patch };
    this.changed?.();
  };
}

export const TabSessionContext = createContext<TabSession | null>(null);
export const useTabSession = () => useContext(TabSessionContext);

export function readWorkspace() {
  try {
    const data = JSON.parse(localStorage.getItem(key) ?? 'null');
    if (Array.isArray(data?.tabs)) {
      const tabs: WorkspaceTab[] = [];
      let activeId = 1;
      for (const [index, item] of data.tabs.entries()) {
        const route = string(item?.route);
        if (!route || !(isMenuRoute(route) || (Object.hasOwn(icons, route) && route !== 'workspace'))) continue;
        const session = new TabSession(readSnapshot(item.state));
        const id = tabs.length + 1;
        if (index === data.active) activeId = id;
        tabs.push({ id, route: route as Route, projectId: string(item.projectId), session,
          destination: session.snapshot.record ?? string(item.destination) });
      }
      if (tabs.length) return { tabs, activeId };
    }
  } catch {
    // 이전 형식이나 손상된 설정은 마지막으로 열었던 화면으로 대체한다.
  }
  const tabs: WorkspaceTab[] = [{ id: 1, route: initialRoute(), session: new TabSession() }];
  return { tabs, activeId: 1 };
}

export function persistWorkspace(tabs: WorkspaceTab[], activeId: number) {
  try {
    localStorage.setItem(key, JSON.stringify({
      active: tabs.findIndex(tab => tab.id === activeId),
      tabs: tabs.map(({ route, projectId, destination, session }) => ({
        route, projectId, destination: route === 'graph' ? destination : undefined, state: session.snapshot,
      })),
    }));
  } catch {
    // 저장소가 가득 차거나 비활성화된 경우에도 현재 탭은 계속 사용할 수 있다.
  }
}
