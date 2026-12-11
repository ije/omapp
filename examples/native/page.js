import { hash, verify, ffiAdd, ffiDouble } from './preload.js';

const text = document.getElementById('text');
const a = document.getElementById('a');
const b = document.getElementById('b');
const updateHash = async () => {
  const value = text.value;
  const encoded = await hash(value);
  const ok = await verify(encoded, value);
  // WARNING: A newer input can finish first, so drop the result of an old one.
  if (text.value !== value) return;
  document.getElementById('hash').textContent = encoded;
  document.getElementById('verify').textContent = ok;
};
const updateSum = () => {
  const x = Number(a.value) | 0, y = Number(b.value) | 0;
  document.getElementById('ffi').textContent = ffiAdd(x, y);
  document.getElementById('callback').textContent = ffiDouble(x);
};
text.addEventListener('input', updateHash);
a.addEventListener('input', updateSum);
b.addEventListener('input', updateSum);
updateHash();
updateSum();
