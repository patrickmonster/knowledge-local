import { useEffect, useRef, useState } from 'react';
import { ImagePlus, ScanBarcode } from 'lucide-react';
import { ErrorText } from '../components/ui';
import { useKnowledgeLanguage } from './knowledgeLanguage';

export function BarcodeInput({ name, value, disabled, onChange }: {
  name: string; value: string; disabled: boolean; onChange: (value: string) => void;
}) {
  const text = useKnowledgeLanguage();
  const [camera, setCamera] = useState(false);
  const [reading, setReading] = useState(false);
  const [error, setError] = useState('');
  const video = useRef<HTMLVideoElement>(null);
  const file = useRef<HTMLInputElement>(null);
  const change = useRef(onChange);
  useEffect(() => { change.current = onChange; }, [onChange]);
  const unavailable = text('Camera unavailable. Use an image or type the code.', '카메라를 사용할 수 없습니다. 이미지를 선택하거나 코드를 직접 입력하세요.');

  useEffect(() => {
    if (!camera || disabled) return;
    let closed = false;
    let stream: MediaStream | undefined;
    let timer: number | undefined;
    const stop = () => {
      closed = true;
      clearInterval(timer);
      stream?.getTracks().forEach(track => track.stop());
    };
    const start = async () => {
      stream = await navigator.mediaDevices.getUserMedia({ video: { facingMode: { ideal: 'environment' } }, audio: false });
      const target = video.current;
      if (closed || !target) return stop();
      target.srcObject = stream;
      await target.play();
      const decode = (await import('./barcode')).createDecoder();
      if (closed) return;
      timer = window.setInterval(() => {
        if (document.hidden || !target.getClientRects().length) {
          stop();
          setCamera(false);
          return;
        }
        const code = decode(target);
        if (code) {
          stop();
          setCamera(false);
          change.current(code);
        }
      }, 300);
    };
    void start().catch(() => {
      if (closed) return;
      stop();
      setError(unavailable);
      setCamera(false);
    });
    return stop;
  }, [camera, disabled, unavailable]);

  const read = async (source: File) => {
    setReading(true);
    setError('');
    const url = URL.createObjectURL(source);
    try {
      const image = new Image();
      image.src = url;
      await image.decode();
      const code = (await import('./barcode')).createDecoder()(image);
      if (!code) throw new Error();
      change.current(code);
    } catch { setError(text('No code found. Try a clearer image.', '코드를 읽지 못했습니다. 더 선명한 이미지를 선택해 주세요.')); }
    finally { URL.revokeObjectURL(url); setReading(false); }
  };
  return <div className="field menu-code"><span>{name}</span>
    <div className="button-row">
      <input aria-label={name} value={value} disabled={disabled || camera || reading} onChange={event => onChange(event.target.value)}
        placeholder={text('Scan or type a code', '스캐너 또는 직접 입력')} />
      <button className="button compact secondary" type="button" disabled={disabled || reading}
        onClick={() => { setError(''); setCamera(!camera); }}>
        <ScanBarcode size={15} />{camera ? text('Stop camera', '카메라 끄기') : text('Scan', '카메라 스캔')}
      </button>
      <input hidden type="file" ref={file} accept="image/png,image/jpeg,image/webp" onChange={event => {
        const source = event.target.files?.[0];
        event.target.value = '';
        if (source) void read(source);
      }} />
      <button type="button" className="button compact secondary" disabled={disabled || reading || camera} onClick={() => file.current?.click()}>
        <ImagePlus size={15} />{reading ? text('Reading…', '인식 중…') : text('Read image', '이미지 인식')}
      </button>
    </div>
    {camera && <video muted playsInline ref={video} />}
    <ErrorText error={error} />
  </div>;
}
