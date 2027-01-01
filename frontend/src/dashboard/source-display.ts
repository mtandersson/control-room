import type { Credit } from '../api/generated/types.gen';
import catalog from './source-catalog.json' with { type: 'json' };

// This is public, reviewed registry metadata, not a list of active providers.
export const sourceCatalog = catalog;
export const sourcesNavigation = Symbol('sources-navigation');
export const creditKey = (credit: Credit) => JSON.stringify([credit.attribution, credit.source, credit.terms]);

/** One exact credit at the bottom of a card, with every affected reading or
 * section retained in its contextual disclosure. */
export function groupSourceContexts(entries: {credit:Credit;context:string}[]): {credit:Credit;context:string}[] {
  const groups = new Map<string,{credit:Credit;contexts:Set<string>}>();
  for (const {credit,context} of entries) {
    const key=creditKey(credit), group=groups.get(key)??{credit,contexts:new Set<string>()};
    group.contexts.add(context); groups.set(key,group);
  }
  return [...groups.values()].map(({credit,contexts})=>({credit,context:[...contexts].join(', ')}));
}

const ENTSOE_TERMS = 'https://transparencyplatform.zendesk.com/hc/en-us/articles/40921911218961-Legal-Terms-and-Conditions';
const ENTSOE_SOURCE = 'https://transparency.entsoe.eu/';
const REBASE_SOURCE = 'https://grid.rebase.energy/docs/v1/guides/sources/';

/** ENTSO-E terms §3.1 require the platform to be named visibly. Keep that
 * exact source name, and the Rebase route, without repeating the private-use
 * policy on each card. Only the exact reviewed credits are shortened; other
 * providers (including unknown ones) keep their full credit visible. */
export function entsoeCredit(credit: Credit): 'direct'|'rebase'|null {
  if (credit.terms !== ENTSOE_TERMS) return null;
  if (credit.source === ENTSOE_SOURCE && credit.attribution === 'ENTSO-E Transparency Platform. Private use; not licensed for republication.') return 'direct';
  if (credit.source === REBASE_SOURCE && (credit.attribution === 'ENTSO-E Transparency Platform, via Rebase Grid API.' || credit.attribution === 'ENTSO-E Transparency Platform, via Rebase Grid API. Private use; not licensed for republication.')) return 'rebase';
  return null;
}

export function compactCreditName(credit: Credit): string {
  const kind=entsoeCredit(credit);
  return kind==='direct' ? 'ENTSO-E Transparency Platform' : kind==='rebase' ? 'ENTSO-E Transparency Platform via Rebase Grid API' : credit.attribution;
}

const names: Record<string,string> = {
  entsoe:'ENTSO-E Transparency Platform', 'rebase-entsoe':'ENTSO-E via Rebase',
  svk:'Svenska kraftnät', 'rebase-svk':'Svenska kraftnät via Rebase',
  fingrid:'Fingrid', energinet:'Energinet', 'rebase-energinet':'Energinet via Rebase',
  elexon:'Elexon BMRS', 'rebase-bmrs':'Elexon BMRS via Rebase',
  'rebase-eirgrid':'EirGrid via Rebase', 'rebase-mavir':'MAVIR via Rebase',
  'rebase-ned':'Nationaal Energie Dashboard via Rebase', 'rebase-litgrid':'Litgrid via Rebase',
  esett:'eSett', 'rebase-esett':'eSett via Rebase', eurostat:'Eurostat', scb:'Statistics Sweden (SCB)',
  ecb:'European Central Bank', nbu:'National Bank of Ukraine', bnm:'National Bank of Moldova',
  neso:'National Energy System Operator (NESO)', opem:'OPEM', elma:'Elma', epias:'EPİAŞ',
  'rebase-epias':'EPİAŞ via Rebase', jao:'JAO Publication Tool', 'rebase-jao':'JAO via Rebase',
  elprisetjustnu:'Elpriset just nu',
};
export const sourceName = (id: string) => names[id] ?? id;
const seriesNames: Record<string,string> = {
  'day-ahead-price':'Day-ahead price', 'physical-flow':'Physical flow', 'transfer-capacity':'Transfer capacity',
  'nordic-max-exchange':'Nordic maximum exchange', 'total-load':'Total load', generation:'Generation by type',
  frequency:'Grid frequency', 'monthly-production':'Monthly production', 'settled-production':'Settled production',
  'settlement-consumption':'Settled consumption', 'monthly-use':'Monthly consumption', 'exchange-rate':'Exchange rates',
};
// The legacy Elexon rights key is not the actual product measure. Its
// adapter reads the market index, not the GB day-ahead auction.
export const seriesName = (series: string, provider?: string) => provider==='elexon' && series==='day-ahead-price' ? 'Market index price (not day-ahead auction)' : seriesNames[series] ?? series;
const scopeNames: Record<string,string> = {
  'private-live|SE1-SE4':'Sweden and its connections', 'private-live|europe':'Europe overview',
  'private-live|power':'Production, consumption and frequency',
};
export const scopeName = (scope: string) => scopeNames[scope] ?? scope;
export const termsName = (terms: string) => terms === 'https://creativecommons.org/licenses/by/4.0/' ? 'CC BY 4.0'
  : terms === 'https://creativecommons.org/publicdomain/zero/1.0/' ? 'CC0' : 'Terms';
