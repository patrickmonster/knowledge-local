import { MessagesSquare, BookOpen, Bug, Calendar, CalendarDays, CircleAlert, ClipboardList, FileText, Flag, Folder, GitBranch, LayoutGrid, Lightbulb, ListChecks, Network, Package, Plug, ScanSearch, Settings2, ShieldCheck, Sparkles, SquareTerminal, Star, Users, Waypoints } from 'lucide-react';
import { entryKinds, type EntryKind } from './api';
import { isMenuRoute, type MenuRoute } from './menus';

export const navGroups = [
  { name: 'workspace', routes: ['dashboard', 'search', 'aiChat', 'documents', 'wiki', 'graph'] },
  { name: 'collaboration', routes: ['task', 'todo', 'issue', 'decision'] },
  { name: 'library', routes: ['rule', 'skill', 'memory', 'prompt'] },
] as const;

export const footerRoutes = ['mcp', 'settings'] as const;
export type StaticRoute = typeof navGroups[number]['routes'][number] | typeof footerRoutes[number];
export type Route = StaticRoute | MenuRoute;
export const customIcons = {
  folder: Folder, users: Users, bug: Bug, lightbulb: Lightbulb, star: Star, calendar: Calendar, package: Package, flag: Flag,
};
export const icons = {
  dashboard: LayoutGrid, aiChat: MessagesSquare, search: ScanSearch, documents: FileText, wiki: BookOpen, graph: Waypoints,
  task: CalendarDays, todo: ListChecks, issue: CircleAlert, decision: GitBranch, rule: ShieldCheck,
  skill: Sparkles, memory: ClipboardList, prompt: SquareTerminal, mcp: Plug, settings: Settings2,
  workspace: Network,
};

export function isEntryRoute(route: Route): route is EntryKind {
  return (entryKinds as readonly string[]).includes(route);
}

export function initialRoute(): Route {
  try {
    const stored = localStorage.getItem('knowledge.route');
    if (stored && (isMenuRoute(stored) || (Object.prototype.hasOwnProperty.call(icons, stored) && stored !== 'workspace'))) return stored as Route;
  } catch {
    // WebView 저장소 접근이 실패하면 기본 화면을 표시한다.
  }
  return 'documents';
}
