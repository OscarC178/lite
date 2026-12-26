// fix10 test script: the handler reads an id that does not exist (the input is "servings").
// line 3
document.getElementById('scale').addEventListener('click', function () {
  var n = Number(document.getElementById('serving-count').value);
  document.getElementById('res').textContent = 'Flour ' + (225 * n / 8) + ' g';
});
