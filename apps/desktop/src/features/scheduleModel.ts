import { setProperty, splitBody, type MenuField, type LayoutConfig } from '../menus';

export type Item = { id: string; title: string; body: string; favorite?: boolean };
const dayMs = 86400000;
// Calendar days are integers, independent of DST and the webview's timezone.
export const iso = (day: number) => new Date(day * dayMs).toISOString().slice(0, 10);
export const dateOf = (day: number) => new Date(day * dayMs);
export function today() {
  const now = new Date();
  return Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()) / dayMs;
}
export function month(day: number, offset = 0) {
  const date = dateOf(day);
  return Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + offset, 1) / dayMs;
}
export function parseDay(value: string) {
  const day = Date.parse(value + 'T00:00:00Z') / dayMs;
  return Number.isInteger(day) && iso(day) === value ? day : undefined;
}

export function scheduleConfig(fields: MenuField[], config: LayoutConfig = {}) {
  const named = (re: RegExp) => fields.find(field => re.test(field.name))?.name;
  const dates = fields.filter(field => field.type === 'date');
  const startField = config.startField ?? named(/^(시작일|시작|start[ _]?date|start)$/i) ??
    named(/^(날짜|일자|일정일|date)$/i) ?? dates[0]?.name;
  const end = named(/^(종료일|마감일|종료|end([ _]?date)?|due)$/i);
  return {
    titleField: named(/^(작업명|제목|일정명|항목명|이름|name|title|task)$/i) ?? (fields[0]?.type === 'text' && fields[0].name !== startField ? fields[0].name : undefined),
    startField, endField: end && end !== startField ? end : dates.find(f => f.name !== startField)?.name,
    statusField: named(/^(상태|진행 단계|status|stage)$/i) ?? fields.find(f => f.type === 'select')?.name,
    subtitleField: named(/^(브랜치|branch)$/i), assigneeField: named(/^(담당자|assignee)$/i),
    progressField: named(/^(진행률|progress)$/i), milestoneField: named(/^(마일스톤|milestone)$/i),
    dependencyField: named(/^(선행 작업|의존성|dependencies)$/i), parentField: named(/^(상위 작업|parent)$/i),
    todoField: named(/^(할 일 ID|todo_id)$/i), taskField: named(/^(작업 이력 ID|task_id)$/i),
    ...config,
  };
}

export function datedBody(body: string, config: LayoutConfig, start: number, end: number) {
  if (!config.startField) return body;
  const updated = setProperty(body, config.startField, iso(start));
  return config.endField ? setProperty(updated, config.endField, iso(end)) : updated;
}

export function statusColor(status: string, colors?: Record<string, string>) {
  const override = colors?.[status];
  if (typeof override === 'string' && /^#[\da-f]{6}$/i.test(override)) return override;
  if (/^(완료|done|completed)$/i.test(status)) return '#10B981';
  if (/^(진행 중|진행중|in progress|in_progress)$/i.test(status)) return '#F59E0B';
  if (/^(취소|cancelled|canceled)$/i.test(status)) return '#9CA3AF';
  const palette = ['#6366F1', '#0284C7', '#9333EA', '#0D9488', '#DB2777'];
  return palette[Array.from(status).reduce((n, c) => n + c.charCodeAt(0), 0) % palette.length];
}

export function viewGroups<T extends Item>(items: T[], config: LayoutConfig) {
  const order = new Map(config.order?.map((id, index) => [id, index]));
  const rows = items.map(item => ({ item, fields: new Map(splitBody(item.body).properties) }));
  const { filterField, filterValue, sortField, groupField } = config;
  if (sortField) rows.sort((a, b) => (a.fields.get(sortField) ?? '').localeCompare(b.fields.get(sortField) ?? '',
    undefined, { numeric: true }) * (config.descending ? -1 : 1));
  else if (order.size) rows.sort((a, b) => (order.get(a.item.id) ?? Infinity) - (order.get(b.item.id) ?? Infinity));
  const groups = new Map<string, T[]>();
  for (const { item, fields } of rows) {
    if (filterField && filterValue && !(fields.get(filterField) ?? '').toLowerCase().includes(filterValue.toLowerCase())) continue;
    const key = fields.get(groupField ?? '') ?? '';
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key)!.push(item);
  }
  return groups;
}

export function scheduleRows(items: Item[], config: LayoutConfig) {
  const rows = items.map(item => {
    const fields = new Map(splitBody(item.body).properties);
    const value = (key?: string) => fields.get(key ?? '')?.trim() ?? '';
    const status = value(config.statusField);
    const start = parseDay(value(config.startField));
    const end = value(config.endField) ? parseDay(value(config.endField)) : start;
    const progress = parseFloat(value(config.progressField));
    return {
      id: item.id, title: value(config.titleField) || item.title, subtitle: value(config.subtitleField),
      status, group: value(config.groupField), color: statusColor(status, config.colors), start, end, assignee: value(config.assigneeField),
      valid: start !== undefined && end !== undefined && end >= start,
      progress: Number.isFinite(progress) ? Math.min(100, Math.max(0, progress)) : undefined,
      milestone: /^(true|1|yes|예|마일스톤)$/i.test(value(config.milestoneField)),
      parent: value(config.parentField), dependencies: value(config.dependencyField).split(',').map(s => s.trim()).filter(Boolean),
      todo: value(config.todoField), task: value(config.taskField), conflict: false, depth: 0, links: [] as string[],
    };
  });
  const byId = new Map(rows.map(row => [row.id, row]));
  const byTitle = new Map(rows.map(row => [row.title, row]));
  const find = (key: string) => byId.get(key) ?? byTitle.get(key);
  const children = new Map<string, typeof rows>();
  const byAssignee = new Map<string, typeof rows>();
  for (const row of rows) {
    const parent = find(row.parent);
    if (parent) {
      if (!children.has(parent.id)) children.set(parent.id, []);
      children.get(parent.id)!.push(row);
    }
    if (row.valid && row.assignee) {
      if (!byAssignee.has(row.assignee)) byAssignee.set(row.assignee, []);
      byAssignee.get(row.assignee)!.push(row);
    }
    for (const key of row.dependencies) {
      const before = find(key);
      if (!before?.valid || before === row) continue;
      row.links.push(before.id);
      if (row.valid && before.end! >= row.start!) row.conflict = true;
    }
  }
  for (const group of byAssignee.values()) {
    let latest: typeof rows[number] | undefined;
    for (const row of group.sort((a, b) => a.start! - b.start!)) {
      if (latest && latest.end! >= row.start!) latest.conflict = row.conflict = true;
      if (!latest || row.end! > latest.end!) latest = row;
    }
  }
  const seen = new Set<string>();
  const ordered: typeof rows = [];
  function visit(row: typeof rows[number], depth = 0) {
    if (seen.has(row.id)) return;
    seen.add(row.id);
    row.depth = depth;
    ordered.push(row);
    for (const child of children.get(row.id) ?? []) visit(child, depth + 1);
  }
  for (const row of rows) if (!find(row.parent)) visit(row);
  for (const row of rows) visit(row);
  return ordered;
}
export type ScheduleRow = ReturnType<typeof scheduleRows>[number];
