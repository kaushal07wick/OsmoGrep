import { test } from 'node:test';
import assert from 'node:assert/strict';
import { TranscriptWindow } from './history.ts';
import { fixture } from './test-fixture.ts';

test('only the changing tail and newly visible turns need layout', () => {
  const history = new TranscriptWindow();
  const view = fixture();
  const measured: number[] = [];
  const layout = (first: number) => {
    measured.push(first);
    return {rows:[String(first)], logRows:[0], expandActions:[], codeCopies:[]};
  };
  view.logs = Array.from({length: 100}, (_, i) => ({text:'USER|' + i, level:'Info'}));
  const draw = () => history.read(view, 3, 'dark', layout).rows;
  assert.deepEqual(draw(), ['97','98','99']);
  measured.length = 0;
  assert.deepEqual(draw(), ['97','98','99']);
  assert.deepEqual(measured, []);
  view.stream = 'partial';
  draw();
  assert.deepEqual(measured, [99]);
  view.followTail = false;
  view.scroll = 1;
  assert.deepEqual(draw(), ['96','97','98']);
  assert.deepEqual(measured, [99,96]);
});
