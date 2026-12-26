// Wall estimate: price per square metre of the chosen stone.
function formatPounds(n) {
  return '£' + n.toFixed(2);
}
function estimate() {
  const stone = document.getElementById('stone');
  const area = Number(document.getElementById('area').value || 0);
  const price = Number(stone.value) * area / 10;
  // the call below is misspelt on purpose (the broken button)
  document.getElementById('out').textContent = 'Estimate: ' + fromatPounds(price);
}
document.getElementById('go').addEventListener('click', estimate);
