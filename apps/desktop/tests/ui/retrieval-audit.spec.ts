import { expect, test } from '@playwright/test';

test('프로젝트별 검색 점수 하한을 저장하고 통합 검색 진단을 표시한다', async ({ page }) => {
  await page.addInitScript(() => {
    const projects = [
      { id: 'alpha', name: '알파 지식', path: '/alpha' },
      { id: 'beta', name: '베타 지식', path: '/beta' },
    ];
    let registered = false;
    const floors = new Map<string, number>();
    const requests: { op: string; args: Record<string, unknown> }[] = [];
    Object.assign(window, {
      retrievalRequests: requests,
      __TAURI_INTERNALS__: {
        async invoke(_command: string, { op, args }: { op: string; args: Record<string, unknown> }) {
          requests.push({ op, args });
          const id = String(args.project_id ?? 'alpha');
          switch (op) {
            case 'list_projects': return registered ? projects : [];
            case 'choose_project': registered = true; return projects[0];
            case 'get_project': return projects.find((project) => project.id === id);
            case 'get_settings': return {};
            case 'get_activity': return { changes: 0, approvals: [] };
            case 'get_embedding_status': return { ready: false };
            case 'get_search_thresholds': return { vector_p95_ms: 100, scanned_chunks: 20000, min_score: floors.get(id) ?? 0 };
            case 'set_search_thresholds': floors.set(id, Number(args.min_score)); return {};
            case 'search_ai_chats': return [];
            case 'retrieval_dataset':
            case 'list_benchmark_runs': return [];
            case 'recommend_retrieval_settings': return { status: 'insufficient', options: [] };
            case 'search_across_projects': return {
              requested_mode: args.mode, hits: [],
              projects: [projects[1]].map((project) => ({
                project_id: project.id, project_name: project.name, actual_mode: 'keyword_fallback',
                diagnostics: { elapsed_ms: 1, fallback: 'model_unavailable', total_chunks: 7, unindexed_chunks: 7,
                  min_score: floors.get(project.id), score_excluded: 2 },
              })),
            };
            default: return null;
          }
        },
      },
    });
  });

  await page.goto('/');
  await page.getByRole('button', { name: '폴더 선택' }).click();
  await page.getByRole('button', { name: '통합 검색', exact: true }).first().click();
  await page.getByLabel('검색 품질을 설정할 프로젝트').selectOption('beta');
  await page.getByText('색인 및 검색 품질', { exact: true }).click();
  await page.getByLabel('검색 점수 하한', { exact: true }).fill('0.02');
  await page.getByRole('button', { name: '기준 저장' }).click();
  await expect.poll(() => page.evaluate(() => (
    window as unknown as { retrievalRequests: { op: string; args: unknown }[] }
  ).retrievalRequests.find((entry) => entry.op === 'set_search_thresholds')?.args)).toMatchObject({
    project_id: 'beta', min_score: 0.02,
  });

  await page.getByText('검색 범위 및 옵션', { exact: true }).click();
  await page.getByRole('checkbox', { name: '베타 지식' }).check();
  await page.getByRole('textbox', { name: '문서, 코드, 대화 기록에서 검색…' }).fill('연결');
  await page.getByRole('button', { name: '검색', exact: true }).click();
  const diagnostics = page.locator('.retrieval-diagnostics');
  await expect(diagnostics).toContainText('베타 지식');
  await expect(diagnostics).toContainText('7/7 미색인 청크 (벡터 비교 제외)');
  await expect(diagnostics).toContainText('2 점수 하한 미달로 제외 (0.02)');
});
