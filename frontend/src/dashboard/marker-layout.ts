/** Greedy deterministic label packing in screen coordinates. Expensive DOM
 * labels are selected only at settled camera changes; vector flows stay drawn. */
export type LabelCandidate = {id:string;x:number;y:number;width:number;height:number;priority:number};
function overlaps(a:LabelCandidate,b:LabelCandidate) {
  return Math.abs(a.x-b.x)*2 < a.width+b.width+8 && Math.abs(a.y-b.y)*2 < a.height+b.height+6;
}
export function selectLabels(candidates:LabelCandidate[],width:number,height:number,limit:number,occupied:LabelCandidate[]=[]):LabelCandidate[] {
  const chosen:LabelCandidate[]=[];
  const ordered=[...candidates].sort((a,b)=>b.priority-a.priority||a.id.localeCompare(b.id));
  for(const item of ordered) {
    if(chosen.length>=limit) break;
    if(item.x-item.width/2<0||item.x+item.width/2>width||item.y-item.height/2<0||item.y+item.height/2>height) continue;
    if(occupied.some(other=>overlaps(item,other))||chosen.some(other=>overlaps(item,other))) continue;
    chosen.push(item);
  }
  return chosen;
}
