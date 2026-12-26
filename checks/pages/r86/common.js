// every control logs what was hit into #log, so the reply text shows which one acted
function hit(name){ var l=document.getElementById('log'); l.textContent += 'HIT:'+name+'\n'; }
document.addEventListener('click', function(e){ var t=e.target.closest('button,a,input[type=button],input[type=submit]'); if(t && t.dataset.id){ e.preventDefault(); hit(t.dataset.id);} }, true);
