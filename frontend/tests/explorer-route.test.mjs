import assert from 'node:assert/strict';
import { test } from 'node:test';
import { defaultExplorerFilters, clearExplorerDay } from '../src/dashboard/explorer-filters.ts';
import { readExplorerRoute, writeExplorerRoute } from '../src/dashboard/explorer-route.ts';
const base=()=>new URL('https://example.invalid/?view=data&unrelated=keep');

test('all history is canonical and omitted selection means all, explicit none distinct from empty variant',()=>{
  const url=base();const f=readExplorerRoute(url);assert.equal(f.day,'');assert.equal(f.sources,null);assert.equal(f.areas,null);assert.equal(f.unit,'');
  writeExplorerRoute(url,f);assert.equal(url.search,'?view=data&unrelated=keep');
  const next={...f,initialized:true,measure:'exchange_rate',unit:'SEK/EUR',areas:[],sources:['ecb'],variants:['']};
  writeExplorerRoute(url,next);assert.deepEqual(readExplorerRoute(url),next);assert.equal(url.searchParams.get('dataArea'),'~none');assert.equal(url.searchParams.get('variant'),'');
  writeExplorerRoute(url,null);assert.equal(url.search,'?view=data&unrelated=keep');
});
test('structured date filters round trip, sorting and zero survive; arbitrary text not in URL',()=>{
  const url=base();const f={...defaultExplorerFilters(),initialized:true,measure:'physical_flow',unit:'MW',areas:['AT → CH','SE3 → SE4'],sources:['entsoe','svk'],variants:[''],day:'2026-12-31',start:'03:00',end:'12:00',low:0,high:50,quality:'Recorded',search:'arbitrary secret phrase',sort:'value',desc:false};
  writeExplorerRoute(url,f);assert.deepEqual(readExplorerRoute(url),{...f,search:''});assert.ok(!url.href.includes('secret'));assert.equal(url.searchParams.get('min'),'0');
  writeExplorerRoute(url,clearExplorerDay(f));assert.equal(url.searchParams.has('date'),false);assert.equal(url.searchParams.get('sort'),'value');assert.equal(url.searchParams.has('min'),false);assert.deepEqual(readExplorerRoute(url),clearExplorerDay(f));
});
test('untrusted malformed parameters cannot create an invalid date window or silently widen explicit selections',()=>{
  const url=base();url.searchParams.set('date','2026-02-31');url.searchParams.set('dataFrom','28:10');url.searchParams.set('sort','written');url.searchParams.set('min','Infinity');url.searchParams.set('source','<bad>');
  const f=readExplorerRoute(url);assert.equal(f.day,'');assert.equal(f.invalidDay,true);assert.equal(f.start,'');assert.equal(f.sort,'written');assert.equal(f.low,undefined);assert.deepEqual(f.sources,[]);
  writeExplorerRoute(url,f);assert.equal(url.searchParams.get('date'),'~invalid');assert.equal(url.searchParams.get('source'),'~none');assert.equal(url.searchParams.get('unrelated'),'keep');
});

test('malformed measure or unit clears series selection rather than querying unrelated rows',()=>{
  for(const name of ['measure','unit']){const url=base();url.searchParams.set(name,'<bad>');const f=readExplorerRoute(url);assert.deepEqual(f.areas,[]);assert.deepEqual(f.sources,[]);assert.deepEqual(f.variants,[]);}
});

test('invalid nonblank date cannot widen to all history, unlike deliberate blank',()=>{
  const url=base();url.searchParams.set('date','2026-02-31');const f=readExplorerRoute(url);assert.equal(f.day,'');assert.equal(f.invalidDay,true);assert.equal(f.areas,null);assert.equal(f.sources,null);assert.equal(f.variants,null);
  writeExplorerRoute(url,f);assert.equal(readExplorerRoute(url).invalidDay,true);
  url.searchParams.set('date','');const blank=readExplorerRoute(url);assert.equal(blank.day,'');assert.equal(blank.invalidDay,false);assert.equal(blank.areas,null);
});

test('all-date sort and direction persist independently of date, latest only for rates',()=>{
 for(const sort of ['start','area','source','variant','value','unit','status','written','latest'])for(const desc of [false,true]){
   const url=base();const f={...defaultExplorerFilters(),initialized:true,measure:'exchange_rate',sort,desc};
   writeExplorerRoute(url,f);assert.deepEqual(readExplorerRoute(url),f);
 }
 const url=base();url.searchParams.set('sort','latest');assert.equal(readExplorerRoute(url).sort,'start');
});
