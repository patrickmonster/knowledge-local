import { describe, expect, it } from 'vitest';
import type { KnowledgeDocument } from '../src/api';
import { exploreSchema } from '../src/features/ddlModel';
import { restrictCss } from '../src/features/DesignPreview';
import { wikiSections } from '../src/features/DocumentKnowledge';

const document = (id: string, body: string): KnowledgeDocument => ({
  id, project_id: 'project', title: id, body, tags: [], kind: 'database', status: 'active', revision: 1, updated_at: '',
});

describe('knowledge documents', () => {
  it('combines SQL and Markdown design tables without splitting SQL expressions', () => {
    const ddl = document('DDL', [
      'CREATE TABLE public."Users" (id UUID PRIMARY KEY);',
      "CREATE TABLE items (owner UUID REFERENCES public.users(id), price DECIMAL(10, 2) NOT NULL, label TEXT DEFAULT 'a,b', CONSTRAINT positive CHECK (price > 0));",
      'CREATE INDEX by_owner ON items(owner);',
    ].join('\n'));
    const design = document('Design', [
      '| Table | Description |', '| --- | --- |', '| items | Inventory |',
      '', '### `items`', '| Column | Type | Description |', '| --- | --- | --- |', '| sku | TEXT | Stock identifier |',
    ].join('\n'));
    const tables = exploreSchema([ddl, design]);
    const items = tables.find((table) => table.name === 'items')!;
    expect(items.description).toBe('Inventory');
    expect(items.columns.find((column) => column.name === 'price')?.type).toBe('DECIMAL(10, 2)');
    expect(items.columns.find((column) => column.name === 'sku')?.source.id).toBe('Design');
    expect(items.constraints).toEqual(['CONSTRAINT positive CHECK (price > 0)']);
    expect(items.references).toEqual(['public.users']);
    expect(items.indexes).toEqual(['CREATE INDEX by_owner ON items(owner)']);
    expect(items.sources.map((source) => source.id)).toEqual(['DDL', 'Design']);
  });

  it('keeps identically named tables in separate schemas and accepts index-only sources', () => {
    const tables = exploreSchema([
      document('DDL', 'CREATE TABLE sales.orders (id INT); CREATE TABLE support.orders (ticket INT);'),
      document('Indexes', 'CREATE UNIQUE INDEX orders_id ON sales.orders(id);'),
      document('Constraints', 'ALTER TABLE support.orders ADD CONSTRAINT fk FOREIGN KEY (ticket) REFERENCES sales.orders(id);'),
    ]);
    expect(tables.map((table) => table.name)).toEqual(['sales.orders', 'support.orders']);
    expect(tables[0].indexes).toEqual(['CREATE UNIQUE INDEX orders_id ON sales.orders(id)']);
    expect(tables[1].columns.map((column) => column.name)).toEqual(['ticket']);
    expect(tables[1].constraints).toEqual(['CONSTRAINT fk FOREIGN KEY (ticket) REFERENCES sales.orders(id)']);
    expect(tables[1].references).toEqual(['sales.orders']);
  });

  it('ignores fenced headings and retains exact Unicode section ranges', () => {
    const body = ['한글', '## First', '```md', '## Example', '```', '## Second', 'Text'].join('\n');
    const sections = wikiSections(body);
    expect(sections.map((section) => section.heading)).toEqual(['', 'First', 'Second']);
    expect(body.slice(sections[1].start, sections[1].end)).toBe('## First\n```md\n## Example\n```\n');
  });

  it('removes remote assets, global selectors and device-wide positioning from preview CSS', () => {
    const css = restrictCss([
      '@import "https://example.invalid/test.css";',
      ':host { color: red; }',
      ':HOST { color: blue; }',
      'html.dark .card { color: rgb(200, 100, 0); background: url(https://example.invalid/a); position: fixed; }',
      '.card { --background: image-set("https://example.invalid/b"); padding: 12px; }',
    ].join('\n'));
    expect(css).toContain('.preview-root.dark .card{color:rgb(200, 100, 0)}');
    expect(css).toContain('.card{padding:12px}');
    expect(css).not.toMatch(/url|https|:host|fixed|image-set|@import/i);
  });
});
