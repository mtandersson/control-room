// Named-link contract regression, all values/links/attribution below invented.
// The structural provider/product IDs match the approved server contract.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {geometryAliasForHistory,namedPresentation,sameNamedDescriptor,parallelLanes} from '../src/dashboard/named-link-model.ts';
import {acceptedSnapshot,defaultCoverage,historyIdentity,historyMap,usableCoverage,validHistoryPage} from '../src/dashboard/history-model.ts';
import {direction} from '../src/dashboard/model.ts';

const archive={id:'neso-archive2026',label:'NESO Historic Demand (2026 archive)',kind:'archive'};
const daily={id:'neso-daily',label:'NESO Daily Demand Update',kind:'rolling'};
const spec=(link_id,label,a,b,product=archive)=>({id:`${product.id}-${link_id}`,provider:'neso',upstream_series:`fixture:${product.id}:${link_id}`,link_id,label,a,b,measurement_end:'GB',product,expectedDelaySeconds:product.kind==='archive'?21*86400:86400});
const a=spec('fixture-one','Fixture link A','BE','GB'), b=spec('fixture-two','Fixture link B','BE','GB');
const aDaily=spec('fixture-one','Fixture link A','BE','GB',daily), dk=spec('viking-fixture','Fixture DK link','DK1','GB'), no=spec('northsea-fixture','Fixture NO link','GB','NO2');
const descriptor=s=>({id:s.id,provider:s.provider,upstream_series:s.upstream_series,scope:`physical-named-link|${s.link_id}|${s.a}|${s.b}|${s.measurement_end}|1800s`,
 resolution_seconds:1800,expected_delay_seconds:s.expectedDelaySeconds,unit:'MW',currency:null,
 attribution:{name:'Invented fixture source',licence:'Invented fixture',source_url:'https://example.invalid/fixture'},
 geometry:{kind:'named_link',link_id:s.link_id,a:s.a,b:s.b,measurement_end:s.measurement_end,label:s.label},product:s.product});
const coverage=[a,b,aDaily,dk,no].map(s=>({series:descriptor(s),earliest_start:'2026-01-15T00:00:00Z',latest_end:'2026-01-16T00:00:00Z'}));
const point=(value_milli,status='available',quality='reported')=>({start:'2026-01-15T12:00:00Z',end:'2026-01-15T12:30:00Z',value_milli,status,quality,published_at:null,first_seen:'2026-02-05T12:00:00Z',source_revision:1,adapter_version:'fixture',rights_version:'fixture',delivery_age_seconds:21*86400});
const row=(s,value,status='available',quality='reported')=>({series:descriptor(s),reading:point(value,status,quality),last_known:null});
const at='2026-01-15T12:00:00Z',as_of='2026-02-05T12:00:00Z';
const snapshot=readings=>({mode:'persisted',at,as_of,readings});
test('typed named-link geography, metering end and explicit source product validation',()=>{
 const d=descriptor(dk),p=namedPresentation(d);
 assert.equal(p.a,'DK1');assert.equal(p.mapA,'DK_1');assert.equal(p.b,'GB');assert.equal(p.measurementEnd,'GB');assert.equal(p.product.kind,'archive');
 assert.equal(geometryAliasForHistory('NO2'),'NO_2');assert.equal(namedPresentation(descriptor(no)).mapB,'NO_2');assert.equal(geometryAliasForHistory('SE4'),'SE4');
 for(const corrupt of [{...d,provider:'fixture'},{...d,scope:'physical-flow|DK1|GB|1800s'},{...d,unit:'EUR/MWh'},{...d,resolution_seconds:900},{...d,expected_delay_seconds:86400},{...d,geometry:{...d.geometry,a:'DK_1'}},{...d,geometry:{...d.geometry,measurement_end:'DK1'}},{...d,geometry:{...d.geometry,label:null}},{...d,product:daily},{...d,product:{id:'constructor'}},{...d,product:null},{...d,attribution:{...d.attribution,source_url:'javascript:alert(1)'}}])
   assert.equal(namedPresentation(corrupt),null);
 // Typed V3 foundation alone cannot enable named views before source product
 // metadata and approved link label actually exist.
 const {product,geometry,...old}=d;const {label,...oldGeometry}=geometry;
 assert.equal(namedPresentation({...old,geometry:oldGeometry}),null);
 assert.equal(namedPresentation({...d,product:undefined}),null);
 assert.equal(usableCoverage({mode:'persisted',as_of,series:coverage}).length,5);
 assert.throws(()=>usableCoverage({mode:'persisted',as_of,series:[coverage[0],coverage[0]]}),/Duplicate/);
 for(const mismatch of [{...d,upstream_series:'fixture:other'},{...d,geometry:{...d.geometry,label:'Wrong link'}},{...d,attribution:{...d.attribution,name:'Wrong source'}}])
  assert.equal(sameNamedDescriptor(d,mismatch),false);
});
test('parallel links preserve exact series identities, same link other product never substitutes, signed integer/zero/missing retained',()=>{
 const current=row(a,-1001), second=row(b,0), other=row(aDaily,5000,'available','preliminary');
 const prior={...row(dk,null,'unavailable',null),last_known:{reading:{...point(9000),start:'2026-01-15T11:30:00Z',end:at},age_at_requested_seconds:1800,stale:false}};
 const checked=acceptedSnapshot(snapshot([current,second,other,prior]),at,as_of,coverage);
 const map=historyMap(checked,historyIdentity(descriptor(a)).group,coverage);
 assert.deepEqual(map.borders.map(e=>e.id),[a.id,b.id,dk.id]);assert.equal(map.borders[0].flow.value,-1.001);assert.equal(direction(map.borders[0]),'GB → BE');assert.equal(map.borders[1].flow.value,0);assert.equal(direction(map.borders[1]),'No net flow');assert.equal(map.borders[2].flow.value,null);assert.equal(direction(map.borders[2]),'Unavailable');
 assert.deepEqual(map.borders.slice(0,2).map(e=>e.parallelLane),[-0.5,0.5]);assert.equal(map.borders[2].a,'DK_1');assert.equal(map.borders[2].canonicalA,'DK1');
 assert.ok(map.zones.some(z=>z.id==='NO_2'));assert.ok(map.zones.every(z=>!('price' in z)));
 const otherMap=historyMap(checked,historyIdentity(descriptor(aDaily)).group,coverage);
 assert.equal(otherMap.borders.length,1);assert.equal(otherMap.borders[0].id,aDaily.id);assert.equal(otherMap.borders[0].flow.quality,'preliminary');
 assert.deepEqual(historyMap(snapshot([other]),historyIdentity(descriptor(a)).group,coverage).borders,[],'No archive substitution from daily');
 assert.throws(()=>acceptedSnapshot(snapshot([current,current]),at,as_of,coverage),/Invalid snapshot interval/);
 assert.throws(()=>acceptedSnapshot(snapshot([{...current,series:{...current.series,product:undefined}}]),at,as_of,coverage),/Unmatched named-link snapshot/);
 assert.throws(()=>acceptedSnapshot(snapshot([{...current,series:{...current.series,upstream_series:'bogus'}}]),at,as_of,coverage),/Unmatched named-link snapshot/);
 assert.throws(()=>acceptedSnapshot(snapshot([current]),at,as_of,[]),/Unmatched named-link snapshot/);
 assert.equal(parallelLanes([map.borders[1],map.borders[0]]).get(a.id),-0.5);
 const seriesPage={mode:'persisted',series:descriptor(a),as_of,from:at,to:point(1).end,next_from:null,points:[point(1)]};
 assert.ok(validHistoryPage(seriesPage,descriptor(a),at,seriesPage.to,as_of));
 assert.equal(validHistoryPage({...seriesPage,series:descriptor(aDaily)},descriptor(a),at,seriesPage.to,as_of),false);
 assert.equal(validHistoryPage({...seriesPage,series:{...seriesPage.series,upstream_series:'wrong'}},descriptor(a),at,seriesPage.to,as_of),false);
 assert.equal(validHistoryPage({...seriesPage,points:[{...point(1),end:'2026-01-15T12:15:00Z'}]},descriptor(a),at,seriesPage.to,as_of),false);
});

test('first sparse named import chooses the single reported interval, not an authorized empty product',()=>{
 const cap={mode:'persisted',as_of,series:coverage.map(entry=>entry.series.id===aDaily.id?entry:{...entry,earliest_start:null,latest_end:null})};
 assert.equal(usableCoverage(cap).length,5);
 assert.equal(defaultCoverage(cap,null).series.id,aDaily.id);
 assert.equal(defaultCoverage(cap,a.id).series.id,a.id,'explicit empty source remains visible rather than substitution');
});
