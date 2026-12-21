import { test } from 'node:test';
import assert from 'node:assert/strict';
import { sourceLinks } from './source-links.ts';
import { stripTerminalSequences } from '@earendil-works/pi-tui';
test('source links preserve cell positions, ANSI and source coordinates', () => {
    const text = '🦀 \x1b[31msrc/main.rs:12:4\x1b[0m bad', result = sourceLinks(text, false);
    assert.equal(result.links.length, 1);
    assert.equal(result.links[0]!.x, 3);
    assert.deepEqual(JSON.parse(result.links[0]!.label), { path: 'src/main.rs', line: 12 });
    assert.equal(stripTerminalSequences(result.text), stripTerminalSequences(text));
    assert.ok(result.text.includes('112;166;224'));
    assert.equal(sourceLinks('https://localhost:4173/path and 12:30', false).links.length, 0);
    assert.equal(sourceLinks('x.rs:0 x.rs:99999999999999999', false).links.length, 0);
});

test('file links distinguish workspace files, labeled paths, web links and source diagnostics', () => {
    const row = '🦀 public/index.html · theme.css · [clip](file:///tmp/demo%20movie.mp4) · src/lib.rs:7';
    const result = sourceLinks(row, false);
    assert.equal(stripTerminalSequences(result.text), row);
    assert.deepEqual(result.links.map(l => JSON.parse(l.label)), [
        {path:'public/index.html'}, {path:'theme.css'}, {path:'/tmp/demo movie.mp4'}, {path:'src/lib.rs', line:7}
    ]);
    assert.equal(result.links[0]!.x, 3);
    assert.equal(result.links[3]!.file, undefined);
    assert.deepEqual(sourceLinks('https://example.com/page.html ../secret.txt %2e%2e/private.md bad%1b.md', false).links, []);
    const osc = (url: string, title: string) => '\x1b]8;;' + url + '\x07' + title + '\x1b]8;;\x07';
    const marked = sourceLinks(osc('docs/hello.md#L3', 'Open guide')+' '+osc('https://example.org','file.md'), true);
    assert.deepEqual(marked.links, [{file:true,label:JSON.stringify({path:'docs/hello.md',line:3}),x:0,width:10}]);
});

import {render} from './renderer.ts';
import {fixture} from './test-fixture.ts';
test('chat keeps local and web link actions distinct', () => {
    const frame = render({...fixture(), logs:[{level:'Info', text:'Review index.html and sample.mp4 or see https://example.org/docs.html'}]});
    const files = frame.controls?.filter(c => c.id === 'file').map(c => JSON.parse(c.label!).path);
    assert.deepEqual(files, ['index.html','sample.mp4']);
    assert.equal(frame.controls?.find(c => c.id === 'link')?.label, 'https://example.org/docs.html');
});

test('local document and video names open in the file viewer', () => {
    const files = ['a.doc', 'b.DOCX', 'c.ppt', 'd.pptx', 'e.pdf', 'f.webm', 'g.mkv', 'h.avi'];
    const {links} = sourceLinks(files.join(' '), false);
    assert.deepEqual(links.filter(l => l.file).map(l => JSON.parse(l.label).path), files);
});
