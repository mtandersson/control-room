// ECharts renders each price interval's custom rectangle as a closed SVG path
// with a solid fill and no stroke. Axes/markers are stroked, open paths. Match
// the shape, not a hard-coded palette: continuous colors vary by exact price.
export const priceBarSelector = 'svg path[fill^="#"][d$="Z"]:not([stroke])';
