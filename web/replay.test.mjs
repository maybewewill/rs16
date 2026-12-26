// Run with `node --test web/replay.test.mjs`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

// admin.js reads the page while it loads, so only the functions under test are taken from it.
const source = readFileSync(new URL('./admin.js', import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const take = (name) => source.match(new RegExp(`^function ${name}\\([\\s\\S]*?^}`, 'm'))[0];
const samplePlayersAtTime = new Function(
  `${['wrapAngleDeg', 'lerpAngleDeg', 'samplePlayersAtTime'].map(take).join('\n')}\nreturn samplePlayersAtTime;`,
)();

const at = (t, x) => ({ t, p: x === null ? [] : [[1, 2, 1, 100, x, 0, 0, 0, 16, 0, 0]] });
const xAt = (frames, t) => samplePlayersAtTime({ frames }, t).map((p) => p.x);

test('players move on over the moments the server emptied to keep a long round small', () => {
  const frames = [at(0, 0), at(0.1, null), at(0.2, 20), at(0.3, null), at(0.4, null), at(0.5, 50)];
  for (const [t, x] of [[0, 0], [0.05, 5], [0.1, 10], [0.15, 15], [0.2, 20], [0.35, 35], [0.45, 45], [0.5, 50], [9, 50]]) {
    assert.deepEqual(xAt(frames, t).map((v) => Math.round(v * 1000) / 1000), [x], `at ${t}`);
  }
});

test('a round without players, or with none at its start, shows what there is', () => {
  assert.deepEqual(xAt([], 1), []);
  assert.deepEqual(xAt([at(0, null), at(0.1, null)], 0.05), []);
  assert.deepEqual(xAt([at(0, null), at(0.1, 7)], 0), [7]);
});
