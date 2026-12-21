import {wrapTextWithAnsi,visibleWidth,stripTerminalSequences,sliceByColumn} from '@earendil-works/pi-tui';
import {plain,fit} from './chrome.ts';
export interface FileDiff {file:string;added?:number;removed?:number;preview?:boolean;streaming?:boolean;afterLog?:number|null;lines:{text:string;kind:string;oldLine?:number|null;newLine?:number|null}[]}
const reset='\x1b[0m';
// Keep only the visible rows and exact hidden count for the last long tool result.
type Folded = {lines: string[]; width: number; color: string; rows: string[]; count: number};
let folded: Folded | undefined;
export function toolRows(lines: string[], width: number, color: string, expanded: boolean) {
  const cached = folded;
  if (!expanded && cached && cached.width === width && cached.color === color &&
      cached.lines.length === lines.length && lines.every((line, i) => line === cached.lines[i])) {
    return cached;
  }
  const rows: string[] = [];
  let count = 0, length = 0;
  for (const line of lines) {
    const wrapped = wrapTextWithAnsi(color + line + reset, width);
    count += wrapped.length;
    length += line.length;
    if (expanded) rows.push(...wrapped);
    else if (rows.length < 3) rows.push(...wrapped.slice(0, 3 - rows.length));
  }
  if (!expanded && count > 3 && length <= 256 * 1024) folded = {lines, width, color, rows, count};
  return {rows, count};
}

export function diffLines(diff:FileDiff,width:number,light:boolean,expanded:boolean):string[]{
  expanded = expanded || !!diff.streaming;
  const dim='\x1b[38;2;126;125;116m',ink=light?'\x1b[38;2;45;45;45m':'\x1b[38;2;205;204;193m';
  const added=diff.added??diff.lines.filter(l=>l.kind==='Added').length,removed=diff.removed??diff.lines.filter(l=>l.kind==='Removed').length;
  const lines=['',ink+plain(diff.file)+reset+dim+`  +${added} −${removed}  /  ${diff.preview?'pending approval':'changed'}`+reset];
  const numberWidth=Math.min(6,String(diff.lines.reduce((max,line)=>Math.max(max,line.newLine??line.oldLine??0),1)).length);
  let visualRows=0,hidden=false;
  for(const [index,line] of diff.lines.entries()){
    if(!expanded&&visualRows>=14){hidden=true;break;}
    if(line.kind==='Header'){lines.push(dim+'  '+plain(line.text)+reset);visualRows++;continue;}
    const add=line.kind==='Added',remove=line.kind==='Removed';
    const bg=add?(light?'\x1b[48;2;225;243;226m':'\x1b[48;2;9;30;20m'):remove?(light?'\x1b[48;2;250;226;225m':'\x1b[48;2;39;15;18m'):(light?'\x1b[48;2;243;241;236m':'\x1b[48;2;13;13;13m');
    const color=add?'\x1b[38;2;98;189;122m':remove?'\x1b[38;2;223;122;119m':dim;
    const prefix=String(line.newLine??line.oldLine??'').padStart(numberWidth)+' '+(add?'+':remove?'-':' ')+' ';
    const textWidth=Math.max(1,width-visibleWidth(prefix)-2),remaining=expanded?Infinity:14-visualRows;
    const source=plain(line.text),preview=expanded?source:sliceByColumn(source,0,(remaining+1)*textWidth);
    const visual=wrapTextWithAnsi(preview,textWidth),wrapped=visual.slice(0,remaining);
    wrapped.forEach((text,i)=>{const content=' '+(i?' '.repeat(visibleWidth(prefix)):prefix)+text;lines.push(bg+color+fit(content,width)+' '.repeat(Math.max(0,width-visibleWidth(content)))+reset);});
    visualRows+=wrapped.length;
    if(!expanded&&(preview.length<source.length||visual.length>wrapped.length)){hidden=true;break;}
    if(!expanded&&visualRows>=14&&index<diff.lines.length-1){hidden=true;break;}
  }
  if(!diff.streaming&&(hidden||visualRows>14||diff.lines.length>14))lines.push(dim+(expanded?'  Show less':'  Show more')+reset);
  return lines.map(line=>fit(line,width));
}

export type TranscriptSelection=[[number,number],[number,number]];
export function orderedSelection(range:TranscriptSelection):TranscriptSelection {
  return range[0][0]<range[1][0]||range[0][0]===range[1][0]&&range[0][1]<=range[1][1]?range:[range[1],range[0]];
}
export function selectedTranscript(lines:string[],range?:TranscriptSelection|null):string {
  if(!range)return '';const [from,to]=orderedSelection(range);
  return lines.slice(from[0],to[0]+1).map((line,i)=>stripTerminalSequences(sliceByColumn(line,i===0?from[1]:0,Math.max(0,(from[0]+i===to[0]?to[1]:visibleWidth(line))-(i===0?from[1]:0)))).trimEnd()).join('\n');
}
export function highlightTranscript(line:string,index:number,range:TranscriptSelection|null|undefined,light:boolean):string {
  if(!range)return line;const [from,to]=orderedSelection(range);if(index<from[0]||index>to[0])return line;
  const start=index===from[0]?from[1]:0,end=index===to[0]?to[1]:visibleWidth(line);
  if(end<=start)return line;
  return sliceByColumn(line,0,start)+(light?'\x1b[48;2;90;65;42m\x1b[38;2;255;250;230m':'\x1b[48;2;81;73;60m\x1b[38;2;245;239;220m')+stripTerminalSequences(sliceByColumn(line,start,end-start))+'\x1b[0m'+sliceByColumn(line,end,Math.max(0,visibleWidth(line)-end));
}
