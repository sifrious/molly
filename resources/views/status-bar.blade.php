{{-- The bar at the top of every page. It brings its own styles, because the Blade pages and the React pages share none. --}}
<style>
    .molly-now { background: #122c2a; color: #ebf9f9; font-size: 13px; line-height: 1.5; interpolate-size: allow-keywords; }
    .molly-now::details-content { block-size: 0; overflow: clip; transition: block-size .25s ease, content-visibility .25s allow-discrete; }
    .molly-now[open]::details-content { block-size: auto; }
    .molly-now summary, .molly-now-panel { max-width: 1440px; margin: 0 auto; padding: 8px 32px; }
    .molly-now summary { display: flex; align-items: center; gap: 12px; min-height: 40px; cursor: pointer; list-style: none; }
    .molly-now summary::-webkit-details-marker { display: none; }
    .molly-now summary strong { white-space: nowrap; }
    .molly-now :focus-visible { outline: 2px solid #f5a3d3; outline-offset: 2px; }
    .molly-now-dot { flex: none; width: 10px; height: 10px; border-radius: 50%; background: #7fa9a4; }
    .molly-now[data-state='running'] .molly-now-dot { background: #4dcbcb; animation: molly-now-pulse 1.6s ease-in-out infinite; }
    .molly-now-line { flex: 1 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: #c6e4e1; }
    .molly-now-side { flex: none; margin-left: auto; color: #a9d3d0; }
    .molly-now-toggle { flex: none; width: 9px; height: 9px; margin: -4px 4px 0; border: solid #96dfde; border-width: 0 2px 2px 0; transform: rotate(45deg); transition: transform .25s; }
    .molly-now[open] .molly-now-toggle { transform: translateY(5px) rotate(225deg); }
    .molly-now-panel { display: grid; gap: 16px; padding-bottom: 20px; border-top: 1px solid #2a5f5c; padding-top: 16px; }
    .molly-now-panel h2 { margin: 0; font-size: 17px; line-height: 1.3; }
    .molly-now-panel p { margin: 4px 0 0; overflow-wrap: anywhere; color: #c6e4e1; }
    .molly-now a { color: #96dfde; }
    .molly-now-steps { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 6px; list-style: none; margin: 12px 0; padding: 0; max-width: 640px; }
    .molly-now-steps li { border-top: 4px solid #2a5f5c; padding-top: 4px; color: #a9d3d0; }
    .molly-now-steps .done { border-color: #2fa8a0; }
    .molly-now-steps .current { border-color: #f5a3d3; color: #fff; font-weight: 600; }
    .molly-now-panel dl { display: flex; flex-wrap: wrap; gap: 8px 32px; margin: 0; }
    .molly-now-panel dt { margin: 0; font-size: 11px; font-weight: 400; color: #a9d3d0; } .molly-now-panel dd { margin: 0; }
    .molly-now .molly-now-more { display: inline-block; padding: 8px 14px; border: 1px solid #96dfde; text-decoration: none; }
    .molly-now .molly-now-more:hover { background: #96dfde; color: #122c2a; }
    @keyframes molly-now-pulse { 50% { opacity: .35; } }
    @media (max-width: 700px) { .molly-now summary, .molly-now-panel { padding-left: 16px; padding-right: 16px; } .molly-now-side { display: none; } }
    @media (prefers-reduced-motion: reduce) { .molly-now::details-content, .molly-now-toggle { transition: none; } .molly-now[data-state='running'] .molly-now-dot { animation: none; } }
</style>
@include('molly::status-bar-details')
<script>
    (() => {
        const bar = document.querySelector('.molly-now');
        const refresh = async () => {
            // Leave the panel alone while a link in it has the focus, so the keyboard keeps its place.
            if (document.hidden || bar.querySelector('.molly-now-panel').contains(document.activeElement)) return;
            const response = await fetch(@js(route('molly.status.bar', absolute: false))).catch(() => null);
            if (! response?.ok) return;
            const next = new DOMParser().parseFromString(await response.text(), 'text/html').querySelector('.molly-now');
            if (! next) return;
            bar.dataset.state = next.dataset.state;
            for (const part of ['summary', '.molly-now-panel']) {
                const [shown, fresh] = [bar.querySelector(part), next.querySelector(part)];
                if (shown.innerHTML !== fresh.innerHTML) shown.innerHTML = fresh.innerHTML;
            }
        };
        setInterval(refresh, 5000);
        document.addEventListener('visibilitychange', refresh);
    })();
</script>
