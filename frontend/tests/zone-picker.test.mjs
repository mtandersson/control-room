import {test} from 'node:test';
import assert from 'node:assert/strict';
import catalog from '../src/dashboard/zone-catalog.json' with {type:'json'};
import {mapZoneChoices} from '../src/dashboard/zone-picker.ts';
const ids=query=>mapZoneChoices(catalog,query).map(a=>a.id);
test('canonical and displayed bidding codes rank exact matches first',()=>{
 for(const [query,id] of [['se2','SE_2'],['SE_2','SE_2'],['de-lu','DE_LU'],['DE','DE_LU'],['NO5','NO_5'],['it sard','IT_SARD']])assert.equal(ids(query)[0],id);
});
test('display names, separated terms, case and empty results preserve real choices',()=>{
 assert.equal(ids('german luxembourg')[0],'DE_LU');
 assert.ok(ids('Sweden').includes('SE4'));
 assert.equal(ids('malta')[0],'MT');
 assert.deepEqual(ids('does not exist'),[]);
 assert.equal(ids('').length,catalog.length);
 assert.deepEqual(ids(' ').slice(0,4),['SE_1','SE_2','SE3','SE4']);
 assert.deepEqual(mapZoneChoices([], 'SE4'),[]);
 assert.ok(!mapZoneChoices(catalog.filter(a=>a.id!=='SE4'),'SE4').some(a=>a.id==='SE4'));
});
