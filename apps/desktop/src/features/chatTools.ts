const special: Record<string, [string, string]> = {
  run_terminal: ['터미널 실행', 'Run terminal command'],
  list_git_commits: ['Git 커밋 이력 조회', 'Read Git commit history'],
  list_rules: ['작업 규칙 확인', 'Read project rules'],
  list_skills: ['관련 스킬 찾기', 'Find relevant skills'],
  get_skill: ['스킬 지침 읽기', 'Read skill instructions'],
  project_context: ['프로젝트 문서·코드 확인', 'Read project documents and code'],
  search_knowledge: ['문서·코드 추가 검색', 'Search project knowledge'],
  get_project_overview: ['프로젝트 개요 조회', 'Read project overview'],
  get_usage_stats: ['프로젝트 통계 조회', 'Read project statistics'],
  list_work_areas: ['작업 영역 조회', 'Read work areas'],
  link_documents: ['문서 연결', 'Link documents'],
  unlink_documents: ['문서 연결 해제', 'Unlink documents'],
  link_issue_todo: ['이슈와 할 일 연결', 'Link issue and to-do'],
  restore_version: ['문서 이전 버전 복원', 'Restore document version'],
};
const verbs: Record<string, [string, string]> = {
  list: ['조회', 'Read'], get: ['조회', 'Read'], create: ['추가', 'Add'], save: ['추가', 'Add'], update: ['수정', 'Edit'],
  delete: ['삭제', 'Delete'], forget: ['삭제', 'Delete'], move: ['이동', 'Move'], archive: ['보관', 'Archive'], restore: ['복원', 'Restore'],
  comment: ['댓글 추가', 'Comment on'], answer: ['답변 추가', 'Answer'], resolve: ['해결', 'Resolve'],
  start: ['시작', 'Start'], finish: ['완료', 'Finish'], resume: ['재개', 'Resume'], cancel: ['취소', 'Cancel'],
};
// Longer names first: task_prompt also starts with task.
const nouns: [RegExp, string, string][] = [
  [/task_prompt/, '프롬프트', 'prompt'], [/concept/, '개념', 'concepts'], [/document_graph/, '지식 그래프', 'knowledge graph'],
  [/document/, '문서', 'document'], [/menu/, '메뉴', 'menu'], [/task/, '작업', 'task'], [/todo/, '할 일', 'to-do'],
  [/issue/, '이슈', 'issue'], [/decision/, '기술 결정', 'decision'], [/rule/, '작업 규칙', 'rule'], [/skill/, '스킬', 'skill'],
  [/memor/, '기억', 'memory'],
];

export function toolLabel(tool: string, ko: boolean) {
  const fixed = Object.hasOwn(special, tool) ? special[tool] : undefined;
  if (fixed) return fixed[ko ? 0 : 1];
  const verb = verbs[tool.split('_')[0]];
  const noun = nouns.find(([pattern]) => pattern.test(tool));
  if (!verb || !noun) return tool;
  return ko ? `${noun[1]} ${verb[0]}` : `${verb[1]} ${noun[2]}`;
}
