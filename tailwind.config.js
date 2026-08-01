/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: {
        ember: {
          50: "#fff7ed",
          100: "#ffedd5",
          200: "#fed7aa",
          300: "#fdba74",
          400: "#fb923c",
          500: "#f97316",
          600: "#ea580c",
          700: "#c2410c",
          800: "#9a3412",
          900: "#7c2d12",
          950: "#431407",
        },
      },
      fontFamily: {
        sans: ["Inter", "system-ui", "sans-serif"],
        mono: ["JetBrains Mono", "Fira Code", "monospace"],
      },
      // The keyframes live in src/styles/index.css, where plain CSS rules
      // (streaming cursor, chat messages) use them too.
      animation: {
        // Slow breathing for the empty-state flame.
        "ember-pulse": "ember-pulse 2s ease-in-out infinite",
        // New chat messages.
        "fade-in-up": "fade-in-up 150ms ease-out",
      },
    },
  },
  plugins: [],
};
