import { createContext } from 'react';

export const fieldTypes = ['text', 'number', 'date', 'select', 'checkbox', 'barcode'] as const;
export type FieldType = typeof fieldTypes[number];
// The name is the stable key for front matter, HTML bindings and tools.
export type MenuField = { name: string; label?: string; type: FieldType; options?: string[] };
export const menuIcons = ['folder', 'users', 'bug', 'lightbulb', 'star', 'calendar', 'package', 'flag'] as const;
export type MenuIcon = typeof menuIcons[number];
export const menuLayouts = ['list', 'table', 'cards', 'progress', 'gantt', 'calendar'] as const;
export type MenuLayout = typeof menuLayouts[number];
export type MenuTool = { label: string; packages: string[]; code: string };
export type Zoom = 'day' | 'week' | 'month';
export const bindings = ['titleField', 'startField', 'endField', 'statusField', 'subtitleField', 'assigneeField',
  'progressField', 'milestoneField', 'parentField', 'dependencyField', 'todoField', 'taskField',
  'filterField', 'sortField', 'groupField'] as const;
export type Binding = typeof bindings[number];
export type LayoutConfig = Partial<Record<Binding, string>> & {
  defaultZoom?: Zoom; editable?: boolean; colors?: Record<string, string>;
  filterValue?: string; descending?: boolean; order?: string[];
};
export type MenuViews = Partial<Record<MenuLayout, LayoutConfig>>;
export type CustomMenu = { layoutConfig?: LayoutConfig; views?: MenuViews; tool?: MenuTool | null; id: string; layout?: MenuLayout; html?: string; name: string; icon: MenuIcon; fields: MenuField[]; template: string };
export type MenuRoute = `menu:${string}`;

export const MenusContext = createContext<CustomMenu[]>([]);

// 메뉴 항목은 종류가 menu:<id>인 지식 문서다. 화면 경로에도 같은 값을 쓴다.
export function menuKind(menu: CustomMenu): MenuRoute {
  return `menu:${menu.id}`;
}

export function isMenuRoute(value: string): value is MenuRoute {
  return value.startsWith('menu:');
}

export function readTool(value: unknown): MenuTool | undefined {
  if (!value || typeof value !== 'object') return;
  const { label, packages, code } = value as Partial<MenuTool>;
  if (typeof label !== 'string' || !label.trim() || label.length > 80 ||
      typeof code !== 'string' || !code.trim() || code.length > 16000 ||
      !Array.isArray(packages) || !packages.length || packages.length > 4) return;
  const names = new Set<string>();
  for (const spec of packages) {
    if (typeof spec !== 'string' || spec.length > 180) return;
    const name = /^((?:@[a-z0-9][a-z0-9._-]*\/)?[a-z0-9][a-z0-9._-]*)@\d{1,9}\.\d{1,9}\.\d{1,9}$/.exec(spec)?.[1];
    if (!name || names.has(name)) return;
    names.add(name);
  }
  return { label: label.trim(), packages, code };
}

// 설정 파일은 백업 복원 등으로 달라질 수 있어 형식이 맞는 메뉴만 사용한다.
export function readMenus(value: unknown): CustomMenu[] {
  if (!Array.isArray(value)) return [];
  return value.filter((menu): menu is CustomMenu => Boolean(menu) && typeof menu.id === 'string'
    && typeof menu.name === 'string' && typeof menu.template === 'string' && Array.isArray(menu.fields)
    && (menu.tool == null || Boolean(readTool(menu.tool)))
    && menu.fields.every((field: MenuField) => typeof field?.name === 'string')
    && (menu.layout == null || menuLayouts.includes(menu.layout))
    && (menu.layoutConfig == null || Boolean(readConfig(menu.layoutConfig, menu.fields)))
    && (menu.views == null || (typeof menu.views === 'object' && !Array.isArray(menu.views)
      && Object.entries(menu.views).every(([key, config]) => menuLayouts.includes(key as MenuLayout)
        && key !== (menu.layout ?? 'list') && readConfig(config, menu.fields)))));
}

export type Property = [name: string, value: string];

// 필드 값은 본문 맨 앞의 front matter에 저장해 검색, 내보내기, MCP에서 함께 읽힌다.
export function splitBody(body: string): { properties: Property[]; content: string } {
  const match = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n(?:\r?\n)?|$)/.exec(body);
  if (!match) return { properties: [], content: body };
  const properties: Property[] = [];
  for (const line of match[1].split(/\r?\n/)) {
    const pair = /^([^:]+): ?(.*)$/.exec(line);
    if (!pair) return { properties: [], content: body };
    properties.push([pair[1], pair[2]]);
  }
  return { properties, content: body.slice(match[0].length) };
}

export function joinBody(properties: Property[], content: string): string {
  if (!properties.length) return content;
  return `---\n${properties.map(([name, value]) => `${name}: ${value}`).join('\n')}\n---\n\n${content}`;
}

export function setProperty(body: string, name: string, value: string): string {
  const { properties, content } = splitBody(body);
  const next: Property = [name, value.replace(/[\r\n]+/g, ' ')];
  return joinBody(properties.some(([key]) => key === name)
    ? properties.map((property) => property[0] === name ? next : property)
    : [...properties, next], content);
}

export function menuBody(menu: CustomMenu): string {
  return joinBody(menu.fields.map((field) => [field.name, '']), menu.template);
}

export function scheduled(layout?: MenuLayout) {
  return layout === 'gantt' || layout === 'calendar';
}

export function viewConfigs(menu: Pick<CustomMenu, 'layout' | 'layoutConfig' | 'views'>): MenuViews {
  return { [menu.layout ?? 'list']: menu.layoutConfig ?? {}, ...menu.views };
}

export function selectDefault(views: MenuViews, layout: MenuLayout): { layout: MenuLayout; layoutConfig: LayoutConfig; views: MenuViews } {
  const { [layout]: config, ...others } = views;
  return { layout, layoutConfig: config ?? {}, views: others };
}

export function readConfig(value: unknown, fields: MenuField[]): LayoutConfig | undefined {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return;
  for (const [key, entry] of Object.entries(value)) {
    if (entry === undefined) continue;
    if (bindings.includes(key as Binding)) {
      if (entry !== '' && !fields.some(field => field.name === entry)) return;
    } else if (key === 'colors') {
      if (!entry || typeof entry !== 'object' || Array.isArray(entry) ||
        !Object.values(entry).every(color => typeof color === 'string' && /^#[\da-f]{6}$/i.test(color))) return;
    } else if (key === 'defaultZoom') {
      if (!['day', 'week', 'month'].includes(entry)) return;
    } else if (key === 'editable' || key === 'descending') {
      if (typeof entry !== 'boolean') return;
    } else if (key === 'filterValue') {
      if (typeof entry !== 'string') return;
    } else if (key === 'order') {
      if (!Array.isArray(entry) || !entry.every(id => typeof id === 'string')) return;
    } else return;
  }
  return value as LayoutConfig;
}
