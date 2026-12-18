{{-- The bar at the top of every page. Its styles are in resources/css/app.css, which every page loads. --}}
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
