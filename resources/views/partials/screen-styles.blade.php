<style>
.screen-groups { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 260px), 1fr)); gap: 24px 20px; }
.screen-groups > div { min-width: 0; display: flex; flex-direction: column; }
.screen-groups > .several { grid-column: 1 / -1; }
.screen-groups .screen-grid { flex: 1; }
.screen-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 260px), 1fr)); gap: 20px; list-style: none; margin: 0; padding: 0; }
.screen-grid li { min-width: 0; }
.screen-tile { display: flex; flex-direction: column; height: 100%; background: var(--plate); border: 1px solid var(--line); color: var(--ink); text-decoration: none; }
.screen-tile:hover { box-shadow: var(--shadow-card); }
.screen-tile:hover .screen-name { text-decoration: underline; }
.screen-frame { display: block; aspect-ratio: 16 / 10; overflow: hidden; background: var(--plate-2); border-bottom: 1px solid var(--hair); }
.screen-frame img { display: block; width: 100%; height: 100%; object-fit: cover; object-position: top; }
.screen-frame.narrow img { width: auto; max-width: 100%; margin: 0 auto; aspect-ratio: 390 / 560; }
.screen-frame.empty { display: flex; flex-direction: column; justify-content: center; gap: 4px; padding: 16px; color: var(--soft); font-size: 12px; overflow-wrap: anywhere; }
.screen-frame.empty b { color: var(--ink); font-size: 13px; }
.screen-frame.empty span { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 5; overflow: hidden; }
.screen-caption { display: flex; flex-direction: column; gap: 3px; padding: 10px 12px 12px; font-size: 12px; overflow-wrap: anywhere; }
.screen-name { font-size: 13px; font-weight: 600; }
.screen-caption .chip { align-self: flex-start; margin-top: 4px; }
.screen-facts { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: 4px 28px; }
.screen-facts b { font-weight: 600; }
.screen-filters { display: grid; grid-template-columns: minmax(200px, 2fr) repeat(5, minmax(0, 1fr)); gap: 12px; align-items: end; }
.screen-filters > div { min-width: 0; }
.screen-filters .row { grid-column: 1 / -1; }
.screen-page { display: grid; grid-template-columns: 340px minmax(0, 1fr); gap: 24px; align-items: start; }
.screen-page > * { min-width: 0; }
.screen-page dl, .screen-about dl { grid-template-columns: minmax(0, 1fr); gap: 2px; }
.screen-page dd + dt { margin-top: 10px; }
.screen-page dd, .screen-about dd { margin: 0; overflow-wrap: anywhere; }
.screen-page dt, .screen-about dt { color: var(--muted); font-size: 12px; font-weight: 400; }
.screen-shot { display: block; width: fit-content; max-width: 100%; border: 1px solid var(--line); background: var(--plate); }
.screen-shot img { display: block; max-width: 100%; height: auto; }
.screen-matrix { width: auto; min-width: 100%; }
.screen-matrix th, .screen-matrix td { overflow-wrap: anywhere; }
.screen-matrix tbody th { width: 200px; min-width: 76px; }
.screen-matrix td:not(:last-child) { width: 280px; }
.screen-cell { display: flex; flex-direction: column; gap: 4px; width: fit-content; color: var(--ink); font-size: 12px; text-decoration: none; }
.screen-cell + .screen-cell { margin-top: 10px; }
.screen-cell .screen-frame { width: var(--cell); max-width: 100%; border: 1px solid var(--line); }
.screen-cell[aria-current] .screen-frame { outline: 3px solid var(--ink); outline-offset: 1px; }
.screen-cell:hover .screen-label { text-decoration: underline; }
.screen-links { list-style: none; margin: 0; padding: 0; }
.screen-more summary { cursor: pointer; padding: 8px 0; }
.screen-links.plate { padding: 8px 16px; }
.screen-links li { padding: 5px 0; border-bottom: 1px solid var(--row-rule); overflow-wrap: anywhere; }
.screen-links li:last-child { border-bottom: 0; }
.screen-turn a:first-child { margin-right: auto; }
.screen-turn { display: flex; justify-content: space-between; gap: 12px 24px; flex-wrap: wrap; }
.screen-turn a { overflow-wrap: anywhere; }
.screen-page pre { font-size: 12px; }
.sheet code { overflow-wrap: anywhere; }
@media (max-width: 1000px) { .screen-page { grid-template-columns: minmax(0, 1fr); } .screen-filters { grid-template-columns: repeat(2, minmax(0, 1fr)); } .screen-filters .wide { grid-column: 1 / -1; } }
@media (max-width: 700px) { .page { padding-inline: 16px; } .masthead-inner { padding-inline: 16px; } .screen-cell .screen-frame { width: min(var(--cell-small), 100%); } .screen-matrix tbody th, .screen-matrix td:not(:last-child) { width: auto; } .screen-matrix th, .screen-matrix td { padding: 7px 8px; } }
</style>
