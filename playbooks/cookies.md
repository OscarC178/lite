# cookies: a consent or cookie banner
1. `litectl look URL` shows the banner's buttons. Choose the most private: `click "Reject all"`
   (also "Decline", "Only necessary", "Refuse").
2. No reject button: `click "Manage options"` (or "Settings", "Customise"), then
   `click "Reject all"` or `click "Save choices"` with nothing switched on. Never "Accept all".
3. One command: `litectl steps 'open URL' 'if text Manage options: click Manage options' 'try click Reject all' 'read'`
4. The page's real content may only load after the choice: `wait TEXT` for it.
