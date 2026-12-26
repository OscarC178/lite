"""With page scripts off, can our own injected code still read and click?"""
import gi
gi.require_version('Gtk','4.0'); gi.require_version('WebKit','6.0')
from gi.repository import Gtk,WebKit,GLib
Gtk.init(); L=GLib.MainLoop(); w=Gtk.Window(); w.set_default_size(600,400)
H='<a id=a href="#hit">go</a><p id=p>page script did not run</p><script>p.textContent="page script RAN"</script>'
def run(markup,js,then):
    v=WebKit.WebView(); s=v.get_settings(); s.set_enable_javascript(js); s.set_enable_javascript_markup(markup); w.set_child(v); w.present()
    def res(o,r):
        try: print(f'javascript={js} markup={markup}:',o.evaluate_javascript_finish(r).to_string(),flush=True)
        except Exception as e: print(f'javascript={js} markup={markup}: our code failed:',e,flush=True)
        then()
    v.connect('load-changed',lambda o,e: e==WebKit.LoadEvent.FINISHED and o.get_uri()=='https://example.com/' and v.evaluate_javascript('var e=document.getElementById("a");e.click();document.getElementById("p").textContent+" | our click landed: "+(location.hash=="#hit")',-1,'agent',None,None,res))
    v.load_html(H,'https://example.com/')
run(True,True,lambda:run(False,True,lambda:run(True,False,L.quit))); GLib.timeout_add_seconds(25,L.quit); L.run()
