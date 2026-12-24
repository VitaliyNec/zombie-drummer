// Два входа с общим временем: 0 — микрофон, 1 — то, что мы сами отдаём на выход
class Capture extends AudioWorkletProcessor {
  constructor() { super(); this.mic = new Float32Array(512); this.ref = new Float32Array(512); this.n = 0; this.on = true; this.port.onmessage = () => { this.on = false; }; }
  process([mic, ref]) {
    if (!this.on) return false;                             // иначе отключённый узел живёт дальше и шлёт тишину
    for (let i = 0; i < 128; i++) {
      let x = 0, r = 0;
      for (const ch of mic) x += ch[i];                     // гитара может прийти во второй канал интерфейса
      for (const ch of ref) r += ch[i] / ref.length;
      this.mic[this.n] = x; this.ref[this.n] = r;
      if (++this.n === 512) { this.port.postMessage({ mic: this.mic.slice(), ref: this.ref.slice(), end: currentTime + (i + 1) / sampleRate }); this.n = 0; }
    }
    return true;
  }
}
registerProcessor('capture', Capture);
