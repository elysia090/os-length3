import {strict as assert} from 'node:assert';
import {test} from 'node:test';
import {fitTerminalGrid, terminalResize, type ResizeRequest} from './terminal-resize.mts';

const size = (cols: number, rows: number) => ({cols, rows});

test('fit uses CSS cells, caps the bounded grid and does not resize a hidden or tiny TTY', () => {
  assert.deepEqual(fitTerminalGrid(763, 398, 7.25, 17.5), size(105, 22));
  assert.deepEqual(fitTerminalGrid(6000, 3000, 7, 17), size(240, 100));
  assert.deepEqual(fitTerminalGrid(16, 17, 8, 17), size(2, 1));
  for (const [w,h,cw,ch] of [[8,17,8,17], [0,17,8,17], [16,16,8,17], [16,17,0,17],
    [16,17,8,NaN], [Infinity,17,8,17]]) assert.equal(fitTerminalGrid(w!, h!, cw!, ch!), undefined);
});

test('the view and the guest take the same size, the latest, once there is a shell and until it ends', () => {
  const order: [string, number, number][] = [], sent: ResizeRequest[] = [];
  const resize = terminalResize(size(80, 24), request => { sent.push(request); order.push(['guest', request.cols, request.rows]); },
    ({cols, rows}) => order.push(['view', cols, rows]));
  resize.offer(size(81, 21));
  resize.offer(size(91, 31));
  assert.deepEqual(order, []);
  resize.activate();
  assert.deepEqual(order, [['view', 91, 31], ['guest', 91, 31]]);
  assert.deepEqual(sent, [{type: 'terminal-resize', cols: 91, rows: 31}]);
  resize.offer(size(91, 31));
  resize.activate();
  for (const none of [undefined, size(1, 100), size(80, 101)]) resize.offer(none);
  assert.equal(sent.length, 1);
  resize.offer(size(80, 24));
  assert.equal(sent.length, 2);
  resize.close();
  resize.offer(size(60, 20));
  assert.equal(sent.length, 2);
});
