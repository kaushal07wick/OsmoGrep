import { sliceByColumn, stripTerminalSequences, visibleWidth } from '@earendil-works/pi-tui';
export function sourceLinks(row: string, light: boolean) {
    const plain = stripTerminalSequences(row), links: {
        file?: boolean;
        label: string;
        x: number;
        width: number;
    }[] = [];
    // Exclude URLs, drive prefixes are accepted; Rust validates the workspace path again.
    for (const m of plain.matchAll(/(?:^|[\s("'`])((?:[A-Za-z]:[\\/])?[\w.@~/-]+\.[\w+-]+):(\d+)(?::(\d+))?/g)) {
        const path = m[1]!, line = Number(m[2]);
        if (!Number.isSafeInteger(line) || line < 1 || line > 4294967295)
            continue;
        const start = m.index! + m[0].indexOf(path), x = visibleWidth(plain.slice(0, start));
        links.push({ label: JSON.stringify({ path, line }), x, width: visibleWidth(m[0].trimStart().replace(/^[('"`]/, '')) });
    }
    // Keep text-only filenames conservative. An OSC 8 label can name any local file.
    function addFile(raw: string, x: number, width: number) {
        if (!width || raw.length > 3072 || links.some(link => x < link.x + link.width && x + width > link.x)) return;
        let path = raw;
        const anchor = /#L([1-9]\d*)$/.exec(raw);
        if (anchor) {
            if (!Number.isSafeInteger(Number(anchor[1]))) return;
            path = raw.slice(0, anchor.index);
        }
        if (/^file:\/\/\//i.test(path)) path = path.slice(7);
        if (/^(?:[a-z][a-z0-9+.-]*:|\/\/)/i.test(path) && !/^[a-z]:[\\/]/i.test(path)) return;
        try { path = decodeURIComponent(path); } catch { return; }
        if (!path || /[\x00-\x1f\x7f]/.test(path) || path.split(/[\\/]/).includes('..')) return;
        const label = JSON.stringify({path, line: anchor ? Number(anchor[1]) : undefined});
        if (Buffer.byteLength(label) <= 4096) links.push({file: true, label, x, width});
    }
    const osc = /\x1b\]8;[^;]*;([^\x07\x1b]+)(?:\x07|\x1b\\)(.*?)\x1b\]8;;(?:\x07|\x1b\\)/g;
    const anchors = [];
    for (const m of row.matchAll(osc)) {
        const x = visibleWidth(row.slice(0, m.index)), width = visibleWidth(m[2]!);
        anchors.push({x, width});
        addFile(m[1]!, x, width);
    }
    const files = /(?:^|[\s("'\x60])((?:file:\/\/)?[\w.@%+\/-]+\.(?:html?|css|scss|jsx?|tsx?|mjs|json|toml|ya?ml|md|markdown|txt|log|csv|rs|py|go|java|swift|c|cpp|h|sh|sql|png|jpe?g|gif|webp|mp4|mov|m4[va]|webm|mkv|avi|wav|mp3|pdf|docx?|pptx?)(?:#L[1-9]\d*)?)(?=$|[\s)"'\x60,;!?\]]|\.(?:\s|$))/gi;
    for (const m of plain.matchAll(files)) {
        const path = m[1]!, x = visibleWidth(plain.slice(0, m.index + m[0].indexOf(path)));
        if (!anchors.some(a => x >= a.x && x < a.x + a.width)) addFile(path, x, visibleWidth(path));
    }
    links.sort((a,b) => a.x - b.x);
    let text = '', at = 0;
    const blue = light ? '\x1b[38;2;38;103;175m' : '\x1b[38;2;112;166;224m';
    for (const link of links) {
        text += sliceByColumn(row, at, link.x - at) + blue + stripTerminalSequences(sliceByColumn(row, link.x, link.width)) + '\x1b[39m';
        at = link.x + link.width;
    }
    return { text: links.length ? text + sliceByColumn(row, at, Math.max(0, visibleWidth(row) - at)) : row, links };
}
