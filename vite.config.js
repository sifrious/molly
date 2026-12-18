import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
    plugins: [react()],
    base: './',
    publicDir: false,
    build: {
        outDir: 'resources/dist',
        emptyOutDir: true,
        manifest: true,
        assetsInlineLimit: 0,
        rollupOptions: { input: 'resources/js/app.jsx' },
    },
});
