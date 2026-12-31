import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { direction, dayStart, stepPoints, QUARTER, formatValue, formatDay, formatInstant, formatClockRange, period, chartTick, withGaps } from '../src/dashboard/model.ts';

const reading = (value, start='2026-01-15T12:00:00Z', end='2026-01-15T12:15:00Z') => ({value,start,end,unit:'EUR/MWh',quality:value===null?'missing':'synthetic',source:'synthetic'});
test('canonical directions, zero vs missing', () => {
  const border = value => ({id:'SE3-SE4',a:'SE3',b:'SE4',flow:reading(value)});
  assert.equal(direction(border(100)), 'SE3 → SE4');
  assert.equal(direction(border(-100)), 'SE4 → SE3');
  assert.equal(direction(border(0)), 'No net flow');
  assert.equal(direction(border(null)), 'Unavailable');
  assert.equal(formatValue(0),'0');
  assert.equal(formatValue(null),'Unavailable');
});
test('zone labels have a single keyed catalog, independent of geometry and provider names', async () => {
  const { zoneDisplayName, shortZone } = await import('../src/dashboard/zone-display.ts');
  const read = path => readFile(new URL(path, import.meta.url)).then(JSON.parse);
  const catalog = await read('../src/dashboard/zone-catalog.json');
  const geo = await read('../src/dashboard/assets/zones.geojson');
  const live = await read('../../src/live/europe_catalog.json');
  const ids = new Set(catalog.map(z => z.id));
  assert.equal(catalog.length, 53);
  assert.equal(ids.size, 53);
  assert.deepEqual(ids, new Set(geo.features.map(f => ({SE_3:'SE3', SE_4:'SE4', DK_2:'DK2'})[f.properties.zone] ?? f.properties.zone)));
  assert.deepEqual([...ids].filter(id => !live.zones.some(z => z.id === id)), ['MT']);
  assert.ok(live.zones.every(z => ids.has(z.id)));
  for (const { id, label, shortLabel } of catalog) {
    assert.ok(label.length && shortLabel.length, id);
    assert.equal(zoneDisplayName(id), label);
    assert.equal(shortZone(id), shortLabel);
  }
  for (const [id, label, compact] of [
    ['SE_1', 'Sweden SE1', 'SE1'], ['SE1', 'Sweden SE1', 'SE1'], ['SE2', 'Sweden SE2', 'SE2'],
    ['DK_1', 'Western Denmark (DK1)', 'DK1'], ['DE_LU', 'Germany and Luxembourg', 'DE'],
    ['DE', 'Germany and Luxembourg', 'DE'], ['IE_SEM', 'Ireland and Northern Ireland', 'IE'],
    ['NL', 'The Netherlands', 'NL'], ['MT', 'Malta', 'MT'], ['IT_NORD', 'Northern Italy (NORD)', 'IT NORD'],
    ['unknown', 'unknown', 'unknown']
  ]) {
    assert.equal(zoneDisplayName(id), label);
    assert.equal(shortZone(id), compact);
  }
});
test('prices preserve negative readings, nulls and discontinuities', () => {
  const points=stepPoints([reading(-5),reading(null,'2026-01-15T12:30:00Z','2026-01-15T12:45:00Z')]);
  assert.equal(points[0][1],-5);
  assert.ok(points.some(p=>p[0]===Date.parse('2026-01-15T12:15:00Z')&&p[1]===null),'gap is not interpolated');
  assert.equal(points.at(-1)[1],null);
});
test('zero prices have no sign and small negative ones keep theirs', () => {
  assert.equal(formatValue(-0),'0');
  assert.equal(formatValue(Math.round(-0.4)),'0');
  assert.equal(formatValue(-0.01),'-0.01');
  assert.equal(formatValue(0.001),'0.001');
  assert.equal(formatValue(-0.001),'-0.001');
});
test('the price table states missing intervals and tells the repeated hour apart', () => {
  // The clock goes back on 25 October 2026: 02:00-03:00 occurs twice.
  const first=reading(-1,'2026-10-25T00:00:00Z','2026-10-25T01:00:00Z'), second=reading(2,'2026-10-25T01:00:00Z','2026-10-25T02:00:00Z');
  const rows=withGaps([second,first],'2026-10-24T22:00:00Z','2026-10-25T23:00:00Z');
  assert.deepEqual(rows.map(r=>[r.start,r.value]),[['2026-10-24T22:00:00.000Z',null],[first.start,-1],[second.start,2],['2026-10-25T02:00:00.000Z',null]]);
  assert.equal(rows.at(-1).end,'2026-10-25T23:00:00.000Z');
  assert.match(period(first),/02:00 GMT\+2/);
  assert.match(period(second),/02:00 GMT\+1/);
  assert.deepEqual(withGaps([first],first.start,first.end),[first]);
});
test('Swedish local midnight handles both DST transitions and 96-slot days', () => {
  for(const [date,slots] of [['2026-03-29T12:00Z',92],['2026-10-25T12:00Z',100],['2026-01-15T12:00Z',96]]) {
    const ms=Date.parse(date);assert.equal((dayStart(ms,1)-dayStart(ms))/QUARTER,slots);
  }
});
test('pinned 53-zone geometry, unique IDs, all polygon rings bounded, closed and nondegenerate', async () => {
  const bytes=await readFile(new URL('../src/dashboard/assets/zones.geojson',import.meta.url));
  assert.equal(createHash('sha256').update(bytes).digest('hex'),'046cb5c5df43f4f1164fc94c2fafd28609897fc6f7d1b313fd0416f2a82b69e5');
  const geo=JSON.parse(bytes);assert.equal(geo.type,'FeatureCollection');assert.equal(geo.features.length,53);
  assert.equal(new Set(geo.features.map(f=>f.properties.zone)).size,53);
  for(const id of ['SE_3','SE_4','DK_2']) assert.ok(geo.features.some(f=>f.properties.zone===id));
  let rings=0;
  for(const feature of geo.features){
    const geom=feature.geometry;assert.ok(['Polygon','MultiPolygon'].includes(geom.type));
    const polygons=geom.type==='Polygon'?[geom.coordinates]:geom.coordinates;
    for(const polygon of polygons) for(const ring of polygon){
      assert.ok(ring.length>=4);assert.deepEqual(ring[0],ring.at(-1));
      assert.ok(ring.every(([x,y])=>Number.isFinite(x)&&Number.isFinite(y)&&Math.abs(x)<=180&&Math.abs(y)<=90));
      const area=ring.slice(1).reduce((sum,[x,y],i)=>sum+ring[i][0]*y-x*ring[i][1],0);
      assert.notEqual(area,0);rings++;
    }
  }
  assert.equal(rings,342);
});


test('midnight stays the same within one local day and its cache remains DST-correct',()=>{
 const base=Date.parse('2026-03-29T00:00:00Z'),first=dayStart(base);
 for(let i=0;i<80;i++) assert.equal(dayStart(base+i*QUARTER),first);
 assert.notEqual(dayStart(Date.parse('2026-03-29T22:00:00Z')),first);
 for(let i=0;i<200;i++) dayStart(Date.parse('2026-01-01T12:00:00Z')+i*86400000);
 assert.equal(new Date(dayStart(Date.parse('2026-10-25T12:00Z'))).toISOString(),'2026-10-24T22:00:00.000Z');
 assert.equal(new Date(dayStart(Date.parse('2026-10-25T12:00Z'),1)).toISOString(),'2026-10-25T23:00:00.000Z');
 assert.equal(new Date(dayStart(Date.parse('2026-03-29T12:00Z'))).toISOString(),'2026-03-28T23:00:00.000Z');
 assert.equal(new Date(dayStart(Date.parse('2026-03-29T12:00Z'),1)).toISOString(),'2026-03-29T22:00:00.000Z');
});


import { selectLabels } from '../src/dashboard/marker-layout.ts';
test('every zone has its own geometry and no-market source metadata remains explicit',async()=>{
 const geo=JSON.parse(await readFile(new URL('../src/dashboard/assets/zones.geojson',import.meta.url)));
 const ids=new Set(geo.features.map(f=>({SE_3:'SE3',SE_4:'SE4',DK_2:'DK2'})[f.properties.zone]??f.properties.zone));
 assert.equal(ids.size,53);assert.deepEqual(geo.features.filter(f=>f.properties.status==='no-market').map(f=>f.properties.zone).sort(),['CY','IS','MT']);
});
test('islands and border towns lie in their own zone',async()=>{
 const geo=JSON.parse(await readFile(new URL('../src/dashboard/assets/zones.geojson',import.meta.url)));
 const inside=([x,y],ring)=>ring.reduce((odd,[a,b],i)=>{const [c,d]=ring[(i+1)%ring.length];return (b>y)!==(d>y)&&x<a+(y-b)/(d-b)*(c-a)?!odd:odd;},false);
 const zonesAt=point=>geo.features.filter(f=>(f.geometry.type==='Polygon'?[f.geometry.coordinates]:f.geometry.coordinates).some(p=>inside(point,p[0])&&!p.slice(1).some(hole=>inside(point,hole)))).map(f=>f.properties.zone);
 assert.deepEqual(zonesAt([11.41,54.8]),['DK_2']); // Lolland
 assert.deepEqual(zonesAt([10.4,55.3]),['DK_1']); // Funen
 assert.deepEqual(zonesAt([-5.93,54.6]),['IE_SEM']); // Belfast
});
test('screen label packing prioritizes active labels and avoids overlap/offscreen labels',()=>{
 const active={id:'active',x:100,y:100,width:80,height:42,priority:1000};
 const overlapping={id:'near',x:110,y:100,width:80,height:42,priority:10};
 const far={id:'far',x:250,y:200,width:80,height:42,priority:9};
 const outside={id:'outside',x:5,y:5,width:80,height:42,priority:999};
 assert.deepEqual(selectLabels([far,overlapping,active,outside],320,300,10).map(p=>p.id),['active','far']);
 assert.deepEqual(selectLabels([far,overlapping,active,outside],320,300,1).map(p=>p.id),['active']);
 assert.deepEqual(selectLabels([overlapping,far],320,300,10,[active]).map(p=>p.id),['far']);
});


test('display periods have one clock per endpoint and preserve timezone, midnight and repeated DST hours',()=>{
 const start='2026-01-15T12:00Z',end='2026-01-15T12:15Z';
 assert.equal(formatDay(start),'15 Jan 2026');
 assert.equal(formatInstant(start),'15 Jan 2026, 13:00 GMT+1');
 assert.equal(formatClockRange(start,end),'13:00 GMT+1 – 13:15 GMT+1');
 assert.equal(period({start,end}),'15 Jan 2026 · 13:00 GMT+1 – 13:15 GMT+1');
 assert.equal(period({start:'2026-01-15T22:45Z',end:'2026-01-15T23:00Z'}),'15 Jan 2026 · 23:45 GMT+1 – 16 Jan 2026, 00:00 GMT+1');
 assert.equal(period({start:'2026-10-25T00:45Z',end:'2026-10-25T01:00Z'}),'25 Oct 2026 · 02:45 GMT+2 – 02:00 GMT+1');
 assert.equal(chartTick(Date.parse(start)), '15 Jan\n13:00 GMT+1');
});

import { majorPlaces, labelCrossesFlow } from '../src/dashboard/place-labels.ts';
test('offline places accept only zoom-appropriate geographic labels, deduplicate tiles and reject unsafe metadata',()=>{
 const feature=(properties,coordinates=[12,55])=>({geometry:{type:'Point',coordinates},properties});
 const country=feature({kind:'country',name:'Exampleland',population:5e6,wikidata:'Q1',min_zoom:2});
 const capital=feature({kind:'locality',kind_detail:'city',name:'Lokalt','name:en':'Capital',capital:'yes',population:80000,wikidata:'Q2',min_zoom:4});
 const major=feature({kind:'locality',kind_detail:'city',name:'Large City',population:500000,wikidata:'Q3',min_zoom:5});
 const town=feature({kind:'locality',kind_detail:'town',name:'Small Town',population:1e6});
 const candidates=[country,capital,capital,major,town,feature({kind:'country',name:'bad\u202e'},[10,50]),feature({kind:'country',name:'Bad coordinate'},[181,0]),feature({kind:'country',name:'Too early',min_zoom:8}),feature({kind:'neighbourhood',name:'Not a city'})];
 assert.deepEqual(majorPlaces(candidates,3),[]);
 assert.deepEqual(majorPlaces(candidates,4.7).map(p=>p.name),['Exampleland','Capital']);
 assert.deepEqual(majorPlaces(candidates,5.8).map(p=>p.name),['Exampleland','Capital','Large City']);
 assert.deepEqual(majorPlaces(candidates,6.8).map(p=>p.name),['Capital','Large City']);
 const duplicate=feature({...capital.properties},[11,55]);
 assert.deepEqual(majorPlaces([capital,duplicate],5),majorPlaces([duplicate,capital],5));
 assert.equal(majorPlaces([feature({...capital.properties,'name:en':'',name:'Fallback'})],5)[0].name,'Fallback');
 assert.deepEqual(majorPlaces([feature({...capital.properties,capital:'6',population:20})],6),[]);
 const neighbourhoods=[feature({kind:'macrohood',name:'Invented District'}),feature({kind:'neighbourhood',name:'Invented Quarter'})];
 assert.deepEqual(majorPlaces(neighbourhoods,12),[]);
 assert.deepEqual(majorPlaces(neighbourhoods,13).map(p=>p.kind),['neighbourhood','neighbourhood']);
});
test('offline context label avoids horizontal/vertical/diagonal physical lines and point markers',()=>{
 const box={id:'place',x:100,y:100,width:50,height:16,priority:1};
 assert.ok(labelCrossesFlow(box,{ax:0,ay:100,bx:200,by:100}));
 assert.ok(labelCrossesFlow(box,{ax:0,ay:83,bx:200,by:83}),'line/arrow padding also reserves 9 pixels outside text');
 assert.ok(labelCrossesFlow(box,{ax:100,ay:10,bx:100,by:200}));
 assert.ok(labelCrossesFlow(box,{ax:0,ay:0,bx:200,by:200}));
 assert.ok(labelCrossesFlow(box,{ax:100,ay:100,bx:100,by:100}));
 assert.equal(labelCrossesFlow(box,{ax:0,ay:0,bx:200,by:0}),false);
 assert.equal(labelCrossesFlow(box,{ax:0,ay:100,bx:60,by:100}),false);
 assert.equal(labelCrossesFlow(box,{ax:200,ay:0,bx:200,by:200}),false);
});

import { boundaryAnchor, pairAnchors, screenGlyph, GLYPH_LENGTH_PX } from '../src/dashboard/flow-anchors.ts';
const rectangle=(x0,y0,x1,y1)=>({type:'Polygon',coordinates:[[[x0,y0],[x1,y0],[x1,y1],[x0,y1],[x0,y0]]]});
test('schematic placement uses a shared seam or the nearest separated polygon edges, never zone centers',()=>{
 const a=rectangle(0,0,1,1),b=rectangle(1,0,2,1),gap=rectangle(4,0,5,1);
 const shared=boundaryAnchor(a,b);assert.equal(shared.kind,'boundary');
 assert.ok(Math.abs(shared.center[0]-1)<1e-8);assert.ok(shared.towardA[0]<1&&shared.towardB[0]>1);
 const separated=boundaryAnchor(a,gap);assert.equal(separated.kind,'gap');
 assert.ok(Math.abs(separated.center[0]-2.5)<1e-8);assert.ok(Math.abs(separated.towardA[0]-1)<1e-8&&Math.abs(separated.towardB[0]-4)<1e-8);
 assert.equal(boundaryAnchor(a,a),null,'overlapping identical geometry cannot authorize a directional anchor');
 assert.equal(boundaryAnchor(rectangle(1,1,2,2),rectangle(0,0,3,3)),null,'nested occupied geometry is not a gap');
 const hole={type:'Polygon',coordinates:[rectangle(0,0,5,5).coordinates[0],rectangle(1,1,4,4).coordinates[0]]};
 assert.equal(boundaryAnchor(rectangle(2,2,3,3),hole).kind,'gap','holes remain unoccupied geometry');
 const resolve=pairAnchors(new Map([['A',a],['B',b],['C',gap]]));
 assert.equal(resolve('A','absent'),null);assert.equal(resolve('A','A'),null);
 assert.strictEqual(resolve('A','B'),resolve('A','B'),'pair computation is cached');
 const reversed=resolve('B','A');assert.deepEqual(reversed.center,shared.center);assert.deepEqual(reversed.towardA,shared.towardB);assert.deepEqual(reversed.towardB,shared.towardA);
});
test('every catalogued zone pair has a finite deterministic schematic anchor including British subsea pairs',async()=>{
 const geo=JSON.parse(await readFile(new URL('../src/dashboard/assets/zones.geojson',import.meta.url)));
 const ids=new Map(geo.features.map(f=>[({SE_3:'SE3',SE_4:'SE4',DK_2:'DK2'})[f.properties.zone]??f.properties.zone,f.geometry]));
 const catalog=JSON.parse(await readFile(new URL('../../src/live/europe_catalog.json',import.meta.url),'utf8'));
 const pairs=catalog.borders.map(({a,b})=>[a,b]);
 assert.ok(pairs.length>50);
 const resolve=pairAnchors(ids);
 for(const [a,b] of pairs){
  const anchor=resolve(a,b);assert.ok(anchor,`${a}↔${b} placement`);
  assert.ok([anchor.center,anchor.towardA,anchor.towardB].flat().every(Number.isFinite),`${a}↔${b} finite`);
  assert.ok(['boundary','gap'].includes(anchor.kind));
  assert.deepEqual(resolve(b,a).center,anchor.center);
  assert.notDeepEqual(anchor.towardA,anchor.towardB);
 }
 assert.equal(resolve('SE3','SE4').kind,'boundary');
 assert.equal(resolve('DE_LU','DK_1').kind,'boundary','simplified outlines may intersect without a common segment');
 for(const [a,b] of [['DK2','SE4'],['GB','NO_2'],['DK_1','GB']])assert.equal(resolve(a,b).kind,'gap');
});
test('short glyph length, sign, zero and missing are stable at all settled viewport scales',()=>{
 const anchor=boundaryAnchor(rectangle(0,0,1,1),rectangle(1,0,2,1));
 const dist=(a,b)=>Math.hypot(a[0]-b[0],a[1]-b[1]);
 for(const zoom of [2,3.8,5,8]){
  const scale=2**zoom,project=([x,y])=>[x*scale+200,-y*scale+100];
  const forward=screenGlyph(anchor,project,625),reverse=screenGlyph(anchor,project,-625);
  assert.equal(forward.kind,'arrow');assert.ok(forward.end[0]>forward.start[0]);
  assert.deepEqual(forward.center,reverse.center);assert.deepEqual(forward.start,reverse.end);assert.deepEqual(forward.end,reverse.start);
  assert.ok(Math.abs(dist(forward.start,forward.end)-GLYPH_LENGTH_PX)<1e-8);
  assert.ok(Math.abs(Math.cos((forward.bearing-reverse.bearing)*Math.PI/180)+1)<1e-8);
  const other=screenGlyph(anchor,project,0),missing=screenGlyph(anchor,project,null);
  assert.equal(other.kind,'zero');assert.equal(missing.kind,'missing');assert.deepEqual(other.center,missing.center);
  assert.deepEqual(other.center,forward.center);
 }
 assert.equal(screenGlyph(anchor,()=>[0,0],123),null,'invalid viewport projection must omit glyph');
});

import { validateOnlineTileJson, onlineTileUrl, fetchOnlineTileJson, fetchOnlineTile, rememberedOnline, rememberOnline, ONLINE_PREFERENCE, ONLINE_TILEJSON } from '../src/dashboard/online-map.ts';
import { roadLabels } from '../src/dashboard/place-labels.ts';
const inventedTileJson = {
 tilejson:'3.0.0',minzoom:0,maxzoom:14,
 tiles:['https://tiles.openfreemap.org/planet/20260101_000000_pt/{z}/{x}/{y}.pbf'],
 vector_layers:['boundary','building','landcover','landuse','place','transportation','water','waterway'].map(id=>({id})),
 attribution:'<script>invented untrusted metadata</script>',glyphs:'https://example.invalid/{fontstack}/{range}.pbf'
};
test('explicit online context only accepts exact snapshot template and geographic vector schema',()=>{
 const valid=validateOnlineTileJson(inventedTileJson);
 assert.deepEqual(Object.keys(valid).sort(),['maxzoom','minzoom','template']);
 assert.equal(onlineTileUrl(valid,14,16383,16383), 'https://tiles.openfreemap.org/planet/20260101_000000_pt/14/16383/16383.pbf');
 for(const url of ['https://evil.invalid/planet/20260101_000000_pt/{z}/{x}/{y}.pbf','https://tiles.openfreemap.org.evil.invalid/planet/20260101_000000_pt/{z}/{x}/{y}.pbf','https://u@tiles.openfreemap.org/planet/20260101_000000_pt/{z}/{x}/{y}.pbf',inventedTileJson.tiles[0]+'?x=1',inventedTileJson.tiles[0].replace('https:','http:'),inventedTileJson.tiles[0].replace('/planet/','/../planet/')])
   assert.equal(validateOnlineTileJson({...inventedTileJson,tiles:[url]}),null);
 for(const patch of [{tilejson:'2.0.0'},{maxzoom:15},{minzoom:1},{vector_layers:[]},{tiles:[valid.template,valid.template]}])assert.equal(validateOnlineTileJson({...inventedTileJson,...patch}),null);
 for(const coords of [[15,0,0],[1,2,0],[1,0,2],[4,-1,0],[4,0.5,0],[-1,0,0]])assert.equal(onlineTileUrl(valid,...coords),null);
});
test('online map transport denies redirects and credentials, bounds bodies, never calls invalid tiles',async()=>{
 const signal=new AbortController().signal;
 const requests=[];
 const fetcher=async(url,options)=>{
   requests.push(url);
   assert.equal(options.credentials,'omit');assert.equal(options.redirect,'error');assert.equal(options.referrerPolicy,'strict-origin');assert.ok(options.signal instanceof AbortSignal && !options.signal.aborted);
   return url===ONLINE_TILEJSON?new Response(JSON.stringify(inventedTileJson)):new Response(new Uint8Array([1,2,3]));
 };
 const tiles=await fetchOnlineTileJson(signal,fetcher);
 assert.deepEqual(new Uint8Array((await fetchOnlineTile(tiles,2,1,1,signal,fetcher)).data),new Uint8Array([1,2,3]));
 await assert.rejects(fetchOnlineTile(tiles,2,4,0,signal,fetcher));
 assert.equal(requests.length,2);
 await assert.rejects(fetchOnlineTileJson(signal,async()=>new Response('x'.repeat(256*1024+1))));
 await assert.rejects(fetchOnlineTile(tiles,0,0,0,signal,async()=>new Response('x',{headers:{'content-length':String(8*1024*1024+1)}})));
 const stopped=new AbortController();stopped.abort();
 await assert.rejects(fetchOnlineTileJson(stopped.signal,async()=>{assert.fail('aborted request must not execute')}));
 await assert.rejects(fetchOnlineTile(tiles,0,0,0,stopped.signal,async()=>{assert.fail('aborted request must not execute')}));
});
test('online context choice defaults off, can be remembered and explicitly revoked',()=>{
 const db=new Map(),storage={getItem:k=>db.get(k)??null,setItem:(k,v)=>db.set(k,v),removeItem:k=>db.delete(k)};
 assert.equal(rememberedOnline(storage),false);
 db.set(ONLINE_PREFERENCE,'true');assert.equal(rememberedOnline(storage),false);
 rememberOnline(storage,true);assert.equal(rememberedOnline(storage),true);
 rememberOnline(storage,false);assert.equal(rememberedOnline(storage),false);
 assert.equal(rememberedOnline(null),false);
 assert.doesNotThrow(()=>rememberOnline({setItem(){throw Error('disabled')}},true));
});
test('zoom-dependent OMT settlement and road labels use bounded visible source features',()=>{
 const feature=(properties,coordinates=[12,55])=>({geometry:{type:'Point',coordinates},properties});
 const features=[feature({class:'country',name:'Invented Country'}),feature({class:'city',rank:4,name:'Invented City'}),feature({class:'town',rank:12,name:'Invented Town'}),feature({class:'village',name:'Invented Village'}),feature({class:'suburb',name:'Invented Quarter'})];
 assert.deepEqual(majorPlaces(features,4.7,'openmaptiles').map(p=>p.kind),['country','city']);
 assert.deepEqual(majorPlaces(features,8,'openmaptiles').map(p=>p.kind),['city','town']);
 assert.deepEqual(majorPlaces(features,13,'openmaptiles').map(p=>p.kind),['city','town','village','neighbourhood']);
 const road={geometry:{type:'LineString',coordinates:[[12,55],[14,57]]},properties:{class:'minor',name:'Invented street'}};
 assert.deepEqual(roadLabels([road],11),[]);
 assert.deepEqual(roadLabels([road,road],12).map(p=>[p.kind,p.name,p.longitude,p.latitude]),[['road','Invented street',13,56]]);
 assert.deepEqual(roadLabels([{...road,properties:{name:'bad\u202e'}}],12),[]);
});

test('the map takes values and their sources as the server gives them', async () => {
  const {europeMap} = await import('../src/dashboard/europe-model.ts');
  const {geometryZone,liveZone} = await import('../src/dashboard/live-model.ts');
  const start='2026-01-15T12:00:00Z', end='2026-01-15T12:15:00Z';
  const anchors=['SE_1','FI','DK_1','SE3','DE_LU'].map(id=>({id,label:id,price:reading(999)}));
  const capacity={at:start,a_to_b:24,b_to_a:48};
  const europe={zones:[{id:'SE_1',status:'ok',source:'elprisetjustnu',price:{start,end,value:0}}],borders:[
    {a:'FI',b:'SE_1',flow:{at:start,mw:-12.4,source:'fingrid'},capacity_kind:'nordic',capacity_at_flow:capacity},
    {a:'DK_1',b:'SE3',flow:{at:start,mw:0},capacity_kind:null},
    {a:'DE_LU',b:'SE4',flow:null,capacity_kind:'nordic',capacity_at_flow:null}
  ]};
  const map=europeMap(anchors,europe,Date.parse(start));
  assert.equal(map.zones[0].price.value,0);
  assert.equal(map.zones[0].price.source,'elprisetjustnu');
  assert.equal(map.zones[1].price,undefined);
  assert.equal(map.borders.length,2,'a connection without a reading is left off');
  assert.equal(direction(map.borders[0]),'SE1 → FI');
  assert.deepEqual([map.borders[0].flow.value,map.borders[0].flow.source,map.borders[0].capacity.share],[-12,'fingrid',26]);
  assert.deepEqual([map.borders[1].flow.value,map.borders[1].flow.source],[0,'entsoe']);
  assert.equal(europeMap(anchors,null).zones.length,anchors.length);
  assert.equal(liveZone('DE_LU'),'DE');
  assert.equal(geometryZone('SE1'),'SE_1');
});
