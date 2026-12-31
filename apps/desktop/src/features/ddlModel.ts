import type { KnowledgeDocument } from '../api';

type Source = Pick<KnowledgeDocument, 'id' | 'title'>;
export type Column = { name: string; type: string; constraints: string; description: string; source: Source };
export type Table = { name: string; description: string; columns: Column[]; constraints: string[]; indexes: string[]; references: string[]; sources: Source[]; sql: string[] };
const part = '(?:"[^"]+"|`[^`]+`|\\[[^\\]]+\\]|[a-z_][\\w$]*)';
const identifier = `${part}(?:\\s*\\.\\s*${part})*`;
const valid = new RegExp(`^${identifier}$`, 'i');
const create = new RegExp(`\\bCREATE\\s+(?:(?:TEMP|TEMPORARY|UNLOGGED)\\s+)?TABLE\\s+(?:IF\\s+NOT\\s+EXISTS\\s+)?(${identifier})\\s*\\(`, 'gi');
const column = new RegExp(`^(${part})\\s+([\\s\\S]+)$`, 'i');

function name(value: string) {
  return (value.match(new RegExp(part, 'gi'))?.at(-1) ?? value).replace(/^["`[]|["`\]]$/g, '').toLowerCase();
}

function tableName(value: string) {
  return value.match(new RegExp(part, 'gi'))?.map(name).join('.') ?? name(value);
}

function splitSql(source: string, stopAtClose = false) {
  const result: string[] = [];
  let quote = '';
  let depth = 0;
  let start = 0;
  let i = 0;
  for (; i < source.length; i++) {
    const character = source[i];
    if (quote) {
      if (character === quote) {
        if (source[i + 1] === quote) i++;
        else quote = '';
      }
      continue;
    }
    if ('"\'`['.includes(character)) { quote = character === '[' ? ']' : character; continue; }
    if (character === '-' && source[i + 1] === '-') {
      const end = source.indexOf('\n', i);
      i = end < 0 ? source.length : end;
      continue;
    }
    if (character === '/' && source[i + 1] === '*') {
      const end = source.indexOf('*/', i + 2);
      i = end < 0 ? source.length : end + 1;
      continue;
    }
    if (character === '(') depth++;
    if (character === ')') {
      if (depth === 0 && stopAtClose) break;
      depth--;
    }
    if (character === ',' && depth === 0) { result.push(source.slice(start, i).trim()); start = i + 1; }
  }
  result.push(source.slice(start, i).trim());
  return { parts: result, end: i };
}

function cells(line: string) {
  return line.trim().replace(/^\||\|$/g, '').split(/(?<!\\)\|/).map((cell) => cell.trim().replace(/^`|`$/g, ''));
}

export function exploreSchema(documents: KnowledgeDocument[]) {
  const tables = new Map<string, Table>();
  const tableFor = (value: string, source: Source) => {
    const key = tableName(value);
    let table = tables.get(key);
    if (!table) {
      table = { name: key, description: '', columns: [], constraints: [], indexes: [], references: [], sources: [], sql: [] };
      tables.set(key, table);
    }
    if (!table.sources.some((item) => item.id === source.id)) table.sources.push(source);
    return table;
  };
  const addReferences = (table: Table, detail: string) => {
    for (const match of detail.matchAll(new RegExp(`\\bREFERENCES\\s+(${identifier})`, 'gi'))) table.references.push(tableName(match[1]));
  };
  const addColumn = (table: Table, entry: Column) => {
    if (!table.columns.some((item) => item.name === entry.name && item.type === entry.type && item.constraints === entry.constraints && item.source.id === entry.source.id)) table.columns.push(entry);
    addReferences(table, entry.constraints);
  };
  for (const document of documents) {
    const source = { id: document.id, title: document.title };
    const body = document.body ?? '';
    if (!/create\s+(?:table|index|unique|temp|temporary|unlogged)|alter\s+table|^\s*\||erDiagram/im.test(body) && !document.tags?.some((tag) => /^(table:|DDL설계서|스키마)/i.test(tag))) continue;
    for (const tag of document.tags ?? []) if (tag.startsWith('table:') && valid.test(tag.slice(6))) tableFor(tag.slice(6), source);
    for (const match of body.matchAll(create)) {
      const offset = (match.index ?? 0) + match[0].length;
      const found = splitSql(body.slice(offset), true);
      if (body[offset + found.end] !== ')') continue;
      const table = tableFor(match[1], source);
      table.sql.push(body.slice(match.index, offset + found.end + 1));
      for (const raw of found.parts) {
        const line = raw.replace(/^(?:\s*--[^\n]*\n|\s*\/\*[\s\S]*?\*\/)+/, '').trim();
        if (/^(?:constraint|primary\s+key|foreign\s+key|unique\s*\(|check\s*\(|exclude)\b|^(?:unique|check)\s*\(/i.test(line)) {
          table.constraints.push(line);
          addReferences(table, line);
        } else if (/^(?:key|index|unique\s+(?:key|index))\s/i.test(line)) table.indexes.push(line);
        else {
          const parsed = column.exec(line);
          if (!parsed) continue;
          const rest = parsed[2];
          const boundary = rest.search(/\s+(?:not\s+null|null|primary\s+key|unique|default|references|check|constraint|collate|generated|comment)\b/i);
          addColumn(table, { name: name(parsed[1]), type: (boundary < 0 ? rest : rest.slice(0, boundary)).trim(),
            constraints: boundary < 0 ? '' : rest.slice(boundary).trim(), description: '', source });
        }
      }
    }
    for (const match of body.matchAll(new RegExp(`\\bCREATE\\s+(?:UNIQUE\\s+)?INDEX\\s+(?:IF\\s+NOT\\s+EXISTS\\s+)?${identifier}\\s+ON\\s+(${identifier})[^;\\n]*`, 'gi'))) {
      tableFor(match[1], source).indexes.push(match[0]);
    }
    const alter = new RegExp(`\\bALTER\\s+TABLE\\s+(?:ONLY\\s+)?(${identifier})\\s+ADD\\s+((?:CONSTRAINT|PRIMARY\\s+KEY|FOREIGN\\s+KEY|UNIQUE|CHECK|EXCLUDE)\\b[^;]+)`, 'gi');
    for (const match of body.matchAll(alter)) {
      const table = tableFor(match[1], source);
      const constraint = match[2].trim();
      table.constraints.push(constraint);
      addReferences(table, constraint);
    }
    const lines = body.split(/\r?\n/);
    let heading = '';
    for (let index = 0; index < lines.length; index++) {
      const line = lines[index];
      const section = /^#{1,6}\s+`?([\w.]+)`?\s*$/.exec(line);
      if (line.startsWith('#')) heading = section?.[1] ?? '';
      if (!line.trimStart().startsWith('|') || !/^\s*\|?\s*:?-{3,}/.test(lines[index + 1] ?? '')) continue;
      const header = cells(line).map((value) => value.toLowerCase());
      const first = header[0];
      const type = header.findIndex((value) => /^(type|data type|형식|타입)$/.test(value));
      const constraint = header.findIndex((value) => /^(constraints?|제약)$/.test(value));
      const description = header.findIndex((value) => /^(description|purpose|role|설명|역할|이유)$/.test(value));
      index += 2;
      for (; index < lines.length && lines[index].trimStart().startsWith('|'); index++) {
        const row = cells(lines[index]);
        if (/^(table|테이블)$/.test(first) && valid.test(row[0])) {
          const table = tableFor(row[0], source);
          table.description ||= row[description] ?? '';
        } else if (/^(column|field|table\.column|컬럼|테이블\.컬럼)$/.test(first) && valid.test(row[0])) {
          const qualified = row[0].lastIndexOf('.');
          const table = qualified >= 0 ? row[0].slice(0, qualified) : heading;
          if (table && valid.test(table)) addColumn(tableFor(table, source), {
            name: name(row[0]), type: row[type] ?? '', constraints: row[constraint] ?? '', description: row[description] ?? '', source,
          });
        } else if (/^(index|인덱스)$/.test(first)) {
          const owner = row.slice(1).map((value) => new RegExp(`^(${identifier})\\s*\\(`, 'i').exec(value)?.[1]).find(Boolean) ?? heading;
          if (owner && valid.test(owner)) tableFor(owner, source).indexes.push(row.join(' · '));
        }
      }
      index--;
    }
    for (const diagram of body.matchAll(/^```mermaid\s*\nerDiagram\b([\s\S]*?)^```/gim)) {
      for (const link of diagram[1].matchAll(/^\s*([\w]+)\s+([|o{}]+(?:--|\.\.)[|o{}]+)\s+([\w]+)\s*:/gm)) {
        const parent = tableFor(link[1], source);
        tableFor(link[3], source).references.push(parent.name);
      }
    }
  }
  return [...tables.values()].sort((a, b) => a.name.localeCompare(b.name));
}
