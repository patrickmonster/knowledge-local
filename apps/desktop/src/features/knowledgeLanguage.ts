import { useLanguage } from '../i18n';
import './knowledge.css';

export function useKnowledgeLanguage() {
  const { language } = useLanguage();
  return (english: string, korean: string) => language === 'ko' ? korean : english;
}
