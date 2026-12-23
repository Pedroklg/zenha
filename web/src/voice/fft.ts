export const SIZE = 960;
type Floats = Float64Array;

const RADICES = [4, 4, 4, 5, 3];

const COS = new Float64Array(SIZE);
const SIN = new Float64Array(SIZE);
for (let i = 0; i < SIZE; i += 1) {
  COS[i] = Math.cos((2 * Math.PI * i) / SIZE);
  SIN[i] = Math.sin((2 * Math.PI * i) / SIZE);
}

const spareRe = new Float64Array(SIZE);
const spareIm = new Float64Array(SIZE);

export function fft(re: Float64Array, im: Float64Array) {
  let [fromRe, fromIm, toRe, toIm]: [Floats, Floats, Floats, Floats] = [re, im, spareRe, spareIm];
  let length = SIZE;
  let stride = 1;
  for (const radix of RADICES) {
    const part = length / radix;
    for (let p = 0; p < part; p += 1) {
      for (let k = 0; k < radix; k += 1) {
        for (let q = 0; q < stride; q += 1) {
          let sumRe = 0;
          let sumIm = 0;
          for (let j = 0; j < radix; j += 1) {
            const angle = (k * (p * stride + (j * SIZE) / radix)) % SIZE;
            const cos = COS[angle]!;
            const sin = SIN[angle]!;
            const at = q + stride * (p + part * j);
            sumRe += fromRe[at]! * cos + fromIm[at]! * sin;
            sumIm += fromIm[at]! * cos - fromRe[at]! * sin;
          }
          const to = q + stride * (radix * p + k);
          toRe[to] = sumRe;
          toIm[to] = sumIm;
        }
      }
    }
    [fromRe, fromIm, toRe, toIm] = [toRe, toIm, fromRe, fromIm];
    length = part;
    stride *= radix;
  }
  re.set(fromRe);
  im.set(fromIm);
}
