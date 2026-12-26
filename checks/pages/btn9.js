// fix9 test script: showNext calls formatSlot, but the function is formatSlots.
const SLOTS = ['10:00', '12:30', '15:00'];
function formatSlots(list) {
  return list.map((s) => 'Tour at ' + s).join(', ');
}

function showNext() {
  document.getElementById('out').textContent = formatSlot(SLOTS);
}
