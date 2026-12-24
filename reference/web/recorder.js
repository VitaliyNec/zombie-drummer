// Последняя минута: левый канал — микрофон, правый — наши барабаны. Хранится только в памяти страницы.
export function createRecorder(sr, sec = 60) {
  const n = Math.ceil(sr * sec), data = new Int16Array(n * 2); let at = 0, full = false;
  const pcm = v => Math.max(-1, Math.min(1, v)) * 32767;
  return {
    push(mic, ref) { for (let i = 0; i < mic.length; i++) { data[at * 2] = pcm(mic[i]); data[at * 2 + 1] = pcm(ref[i]); if (++at === n) { at = 0; full = true; } } },
    get seconds() { return (full ? n : at) / sr; },
    wav() {
      const body = full ? [data.subarray(at * 2), data.subarray(0, at * 2)] : [data.subarray(0, at * 2)], bytes = body.reduce((s, b) => s + b.byteLength, 0), h = new DataView(new ArrayBuffer(44));
      const str = (o, s) => [...s].forEach((c, i) => h.setUint8(o + i, c.charCodeAt(0)));
      str(0, 'RIFF'); h.setUint32(4, 36 + bytes, true); str(8, 'WAVEfmt '); h.setUint32(16, 16, true); h.setUint16(20, 1, true); h.setUint16(22, 2, true);
      h.setUint32(24, sr, true); h.setUint32(28, sr * 4, true); h.setUint16(32, 4, true); h.setUint16(34, 16, true); str(36, 'data'); h.setUint32(40, bytes, true);
      return new Blob([h, ...body], { type: 'audio/wav' });
    },
  };
}
