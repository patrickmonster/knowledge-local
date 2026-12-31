import type { MenuProposal } from '../src/menuGuide';

export const example = {
  summary: '스캔한 코드와 수량을 건별로 저장합니다.', question: '',
  menu: {
    name: '입고 기록', icon: 'package', layout: 'table',
    fields: [{ name: '제품 코드', type: 'barcode' }, { name: '수량', type: 'number' }],
    html: '<section><h2>제품 확인</h2><menu-field name="제품 코드"></menu-field><menu-field name="수량"></menu-field></section>',
    template: '## 메모',
  },
} satisfies MenuProposal;
