// Run with `node --test web/goodbye.test.mjs`.
import assert from 'node:assert/strict';
import test from 'node:test';

import { leaveServer } from './app.js';

function fakes(packets) {
  const log = [];
  let queue = [];
  const game = {
    disconnect: () => {
      log.push('disconnect');
      queue = packets;
    },
    takeNetPackets: () => {
      const out = queue;
      queue = [];
      return out;
    }
  };
  const transport = {
    onPacket: () => log.push('packet'),
    onStateChange: () => log.push('state'),
    send: (pkt) => log.push(`send ${pkt}`),
    close: () => log.push('close')
  };
  return { log, game, transport };
}

test('the goodbye packets go out before the transport closes', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { log, game, transport } = fakes(['a', 'b', 'c']);
  leaveServer(game, transport);
  transport.onPacket('late');
  transport.onStateChange('late');
  assert.deepEqual(log, ['disconnect', 'send a', 'send b', 'send c']);
  t.mock.timers.tick(100);
  assert.deepEqual(log, ['disconnect', 'send a', 'send b', 'send c', 'close']);
});

test('without a goodbye the transport closes at once', () => {
  const { log, game, transport } = fakes([]);
  leaveServer(game, transport);
  assert.deepEqual(log, ['disconnect', 'close']);
  leaveServer(game, null);
  assert.equal(log.length, 2);
});

test('a game that fails still closes the transport', () => {
  const { log, game, transport } = fakes([]);
  const error = console.error;
  console.error = () => {};
  try {
    leaveServer({ ...game, takeNetPackets: () => { throw new Error('trap'); } }, transport);
  } finally {
    console.error = error;
  }
  assert.deepEqual(log, ['disconnect', 'close']);
});
