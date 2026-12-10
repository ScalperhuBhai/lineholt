// Published provenance for the release rehearsal and the two December 10 audit orders.
// Match immutable fill IDs. Other orders in these markets keep their own attribution.
const checks = new Map([
  ['0xc93366a7248ea91316b4b10e59a12aea6b4e021132e19aa4a337a39dda434fc2','release'],
  ['0xab4df2ef280532ba19c5efcd155b1526a2a962cc39c867951c3fe1c7d756573e','audit'],
  ['0xaaf7438b00530c6ea86cb785420564d115c6e1d6f9c416391e7025d9f71bfdd2','audit']
]);
export function fillOrigin(fill) {
  if(fill.source==='practice_automated')return 'automated';
  return checks.get(String(fill.fillId).toLowerCase())||'visitor';
}
