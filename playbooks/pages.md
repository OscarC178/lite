# pages: results over several pages, with filters and sorting
1. Use the site's own filter and sort first (a select takes the option's text):
   `litectl form URL 'Category=Shoes' 'In stock only=on' 'Sort by=Price, low to high' --submit Apply`
   Many sites keep these in the address (`?cat=shoes&sort=price&page=2`); then
   `litectl look 'URL?…&page=1' 'URL?…&page=2'` reads two pages in one command.
2. Only rows that matter: `look URL --for "In stock" --for "shoes"` gives matching rows only.
3. Every page: `litectl steps 'open URL' 'repeat 20: read; click "Next page"'` (stops at the
   last one). To one page: `litectl steps 'open URL' 'until text "4.5 stars": click "Next page"' 'read'`
4. "Cheapest that also…": sort by price, then take the first row that meets the other
   conditions, reading on to later pages until one does. Do not stop at page 1.
