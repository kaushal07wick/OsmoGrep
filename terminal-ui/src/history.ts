import type { CodeCopy } from './code.ts';
import type { View } from './renderer.ts';
import { orderedSelection, selectedTranscript } from './transcript.ts';

interface Block {
  rows: string[];
  logRows: number[];
  codeCopies: CodeCopy[];
  expandActions: {row: number; label: string; start: number}[];
}
interface Turn {
  first: number;
  end: number;
  top: number;
  bottom: number;
  expandable: boolean;
  block?: Block;
}

type Layout = (first: number, end: number, tail: boolean) => Block;

// A user prompt closes the preceding Markdown paragraph. Keep its exact height
// across frames, but retain formatted rows and hit targets only in the viewport.
export class TranscriptWindow {
  private turns: Turn[] = [];
  private logs?: View['logs'];
  private diffs?: View['diffs'];
  private style = '';
  private tail = '';
  private stream = '';
  private copied?: string;

  read(v: View, height: number, style: string, layout: Layout) {
    if (this.logs !== v.logs || this.diffs !== v.diffs || this.style !== style || this.copied !== v.copiedCode) {
      this.turns = [];
      this.logs = v.logs;
      this.diffs = v.diffs;
      this.style = style;
      this.copied = v.copiedCode;
    }
    const turns = this.turns;
    const settled = v.streaming ? Math.min(v.streamingStart ?? 0, v.logs.length) : v.logs.length;
    const tail = JSON.stringify([v.streaming, settled, v.plan]);
    if (turns.at(-1)?.end !== v.logs.length || this.tail !== tail || this.stream !== v.stream) {
      this.tail = tail;
      this.stream = v.stream;
      while (turns.length && turns.at(-1)!.first >= settled) turns.pop();
      let first = turns.pop()?.first ?? 0;
      const measure = (end: number, last: boolean) => {
        const block = layout(first, end, last);
        const top = turns.at(-1)?.bottom ?? 0;
        turns.push({first, end, top, bottom: top + block.rows.length, expandable: !!block.expandActions.length, block});
        first = end;
      };
      for (let i = first + 1; i < settled; i++) {
        const log = v.logs[i]!;
        if (log.kind !== 'Peer' && log.text.startsWith('USER|')) measure(i, false);
      }
      measure(v.logs.length, true);
    }

    const load = (turn: Turn) => turn.block ??= layout(turn.first, turn.end, turn === turns.at(-1));
    const length = turns.at(-1)!.bottom;
    const contentHeight = Math.max(0, height - (v.expandTools && turns.some(t => t.expandable) ? 1 : 0));
    const maxScroll = Math.max(0, length - contentHeight);
    const target = Math.min(v.jumpLog ?? -1, v.logs.length - 1);
    const owner = target >= 0 && turns.find(t => t.end > target);
    const local = owner ? load(owner).logRows[target - owner.first] : undefined;
    const jump = owner && local != null ? owner.top + local : 0;
    const offset = v.jumpLog != null ? jump : v.followTail ? maxScroll : v.scrollTop ?? maxScroll - v.scroll;
    const start = Math.max(0, Math.min(maxScroll, offset));
    const rows: string[] = [], selection: string[] = [];
    const range = v.transcriptSelection && orderedSelection(v.transcriptSelection);
    const codeCopies: Block['codeCopies'] = [], expandActions: Block['expandActions'] = [];
    for (const turn of turns) {
      const {top, bottom} = turn;
      if (range && bottom > range[0][0] && top <= range[1][0]) {
        selection.push(...load(turn).rows.slice(Math.max(0, range[0][0] - top), range[1][0] + 1 - top));
      }
      if (bottom <= start || top >= start + contentHeight) {
        turn.block = undefined;
        continue;
      }
      const block = load(turn);
      rows.push(...block.rows.slice(Math.max(0, start - top), start + contentHeight - top));
      for (const c of block.codeCopies) codeCopies.push({...c, row: top + c.row});
      for (const a of block.expandActions) expandActions.push({...a, row: top + a.row, start: top + a.start});
    }
    const selectionText = range ? selectedTranscript(selection, [[0, range[0][1]], [range[1][0] - range[0][0], range[1][1]]]) : '';
    return {rows, length, codeCopies, expandActions, selectionText, contentHeight, maxScroll, start};
  }
}
