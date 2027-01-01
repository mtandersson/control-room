import assert from 'node:assert/strict';
import { test } from 'node:test';
import { arrowLayout } from '../src/dashboard/flow-layout.ts';
import { projectLink } from '../src/dashboard/projected-link.ts';
import { GLYPH_LENGTH_PX } from '../src/dashboard/flow-anchors.ts';

// A deterministic non-uniform projection and its inverse, with downward Y.
const projection = {
  project: ([x,y]) => [2*x+100, 200-3*y],
  unproject: ([x,y]) => [(x-100)/2, (200-y)/3],
};
const forbidden = () => { throw Error('A file path must not compute the polygon anchor'); };
const close = (actual,expected) => {
  assert.equal(actual.length,expected.length);
  actual.forEach((v,i)=>assert.ok(Math.abs(v-expected[i])<1e-10, `${actual} != ${expected}`));
};

test('file preserves custom label and multi-segment final bearing, including reversal and caller order', () => {
  const placed = arrowLayout([{a:'A',b:'B',path:[[0,0],[20,0],[20,10]],label:[12,3]}]);
  const forward = projectLink(projection,placed('A','B',5),forbidden,5,2);
  assert.equal(forward.placement,'file');assert.equal(forward.kind,'arrow');
  assert.deepEqual(forward.path,[[0,0],[20,0],[20,10]]);
  assert.deepEqual(forward.midpoint,[12,3]);assert.deepEqual(forward.pixel,[124,191]);
  assert.deepEqual(forward.head,[20,10]);assert.equal(forward.bearing,-90);
  const reverse=projectLink(projection,placed('A','B',-5),forbidden,-5,2);
  assert.deepEqual(reverse.path,[[20,10],[20,0],[0,0]]);
  assert.deepEqual(reverse.head,[0,0]);assert.equal(Math.abs(reverse.bearing),180);
  assert.deepEqual(reverse.midpoint,forward.midpoint);
  assert.deepEqual(reverse,projectLink(projection,placed('B','A',5),forbidden,5,2));
});

test('file uses screen-length midpoint, stretches short two-point paths at display scale and preserves missing/zero', () => {
  const placed = arrowLayout([{a:'A',b:'B',path:[[0,0],[20,0],[20,10]]},{a:'B',b:'C',path:[[0,0],[5,0]]}]);
  const multi=projectLink(projection,placed('A','B',5),forbidden,5,2);
  close(multi.midpoint,[17.5,0]);
  const value=projectLink(projection,placed('B','C',5),forbidden,5,2);
  assert.deepEqual(value.pixel,[105,200]);
  close(value.path[0],[-14.5,0]);close(value.path[1],[19.5,0]);
  close(value.head,value.path[1]);
  const zero=projectLink(projection,placed('B','C',0),forbidden,0,2);
  assert.equal(zero.kind,'zero');assert.deepEqual(zero.path,[[2.5,0],[2.5,0]]);assert.deepEqual(zero.head,zero.midpoint);
  const missing=projectLink(projection,placed('B','C',null),forbidden,null,2);
  assert.equal(missing.kind,'missing');assert.deepEqual(missing.path,value.path);
  assert.equal(projectLink(projection,{path:[[0,0]],label:null},forbidden,10,1),null);
  assert.equal(projectLink({...projection,project:()=>[NaN,0]},placed('B','C',5),forbidden,5,1),null);
});

test('automatic boundary and gap share geometry contract without file path scaling; head inset and signs stay truthful', () => {
  for(const kind of ['boundary','gap']) {
    const anchor={kind,center:[10,5],towardA:[9,5],towardB:[11,5]};
    const fallback=()=>anchor;
    const forward=projectLink(projection,null,fallback,625,3);
    assert.equal(forward.placement,kind);assert.equal(forward.kind,'arrow');assert.equal(forward.bearing,0);
    assert.deepEqual(forward.midpoint,anchor.center);assert.deepEqual(forward.pixel,[120,185]);
    assert.equal(projection.project(forward.path[1])[0]-projection.project(forward.path[0])[0],GLYPH_LENGTH_PX);
    assert.equal(projection.project(forward.path[1])[0]-projection.project(forward.head)[0],5);
    const reverse=projectLink(projection,null,fallback,-625,1);
    assert.equal(Math.abs(reverse.bearing),180);assert.deepEqual(reverse.path,[...forward.path].reverse());
    assert.equal(projection.project(reverse.head)[0]-projection.project(reverse.path[1])[0],5);
    const zero=projectLink(projection,null,fallback,0,1);
    assert.equal(zero.kind,'zero');assert.deepEqual(zero.path,[anchor.center,anchor.center]);assert.deepEqual(zero.head,anchor.center);
    const missing=projectLink(projection,null,fallback,null,1);
    assert.equal(missing.kind,'missing');assert.deepEqual(missing.path,forward.path);
  }
  assert.equal(projectLink(projection,null,()=>null,10,1),null);
  assert.equal(projectLink({...projection,project:()=>[0,0]},null,()=>({kind:'gap',center:[0,0],towardA:[-1,0],towardB:[1,0]}),10,1),null);
});
