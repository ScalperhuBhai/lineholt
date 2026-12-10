(() => {
  const book = document.querySelector('.placement-book');
  if (!book) return;
  const button = book.querySelector('.bid-preview');
  const complete = {
    filled: '100%', open: '$0 open', name: 'Your desk', rate: '3.50%',
    label: 'Full annual quote', cost: '$32,500', action: 'Reset example',
    status: 'Example complete. The final $300,000 bid at 3.50% fills the request. The full annual quote is $32,500 before taxes and fees.'
  };
  const initial = {
    filled: '70%', open: '$300,000 open', name: 'Open line', rate: '—',
    label: 'Annual cost so far', cost: '$22,000', action: 'Preview final bid',
    status: 'Example reset. The two bids cover $700,000, with $300,000 still open.'
  };
  const fields = {filled:'[data-filled]',open:'[data-open]',name:'[data-final-name]',rate:'[data-final-rate]',label:'[data-cost-label]',cost:'[data-cost]'};
  button.hidden = false;
  button.addEventListener('click', () => {
    const filling = book.dataset.example === 'open';
    const state = filling ? complete : initial;
    book.dataset.example = filling ? 'filled' : 'open';
    for (const [key, selector] of Object.entries(fields)) book.querySelector(selector).textContent = state[key];
    button.firstChild.nodeValue = state.action + ' ';
    button.querySelector('span').textContent = filling ? '↺' : '→';
    book.querySelector('[role="status"]').textContent = state.status;
  });
})();
