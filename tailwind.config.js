/** @type {import('tailwindcss').Config} */
export default {
  darkMode: 'class',
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: {
        // JGP primary green
        primary: {
          50: "#f0fdf0",
          100: "#dcfcdc",
          200: "#bbf7bc",
          300: "#86ef89",
          400: "#4ade4e",
          500: "#30ba09",
          600: "#22a007",
          700: "#1a7d06",
          800: "#196209",
          900: "#17520a",
          950: "#072d03",
        },
        // Neutros do redesign (cinza-azulado escuro, mesma base do protótipo)
        surface: {
          50: "#f8f9fb",
          100: "#f2f4f7",
          200: "#e6e8ec",
          300: "#d0d5dc",
          400: "#8d96a3",
          500: "#6b7686",
          600: "#4b5563",
          700: "#2c3545",
          800: "#1a202c",
          850: "#161b25",
          900: "#11151d",
          950: "#0b0e14",
        },
        regia: "#2b4766",
      },
      fontFamily: {
        sans: [
          "Inter",
          "-apple-system",
          "BlinkMacSystemFont",
          "Segoe UI",
          "sans-serif",
        ],
      },
      animation: {
        "pulse-slow": "pulse 2s cubic-bezier(0.4, 0, 0.6, 1) infinite",
        "bounce-subtle": "bounce 1s infinite",
        "fade-in": "fadeIn 0.3s ease-in-out",
        "slide-up": "slideUp 0.3s ease-out",
        "wave-1": "wave 1s ease-in-out infinite",
        "wave-2": "wave 1s ease-in-out 0.1s infinite",
        "wave-3": "wave 1s ease-in-out 0.2s infinite",
        "wave-4": "wave 1s ease-in-out 0.3s infinite",
        "wave-5": "wave 1s ease-in-out 0.4s infinite",
      },
      keyframes: {
        fadeIn: {
          "0%": { opacity: "0" },
          "100%": { opacity: "1" },
        },
        slideUp: {
          "0%": { transform: "translateY(8px)", opacity: "0" },
          "100%": { transform: "translateY(0)", opacity: "1" },
        },
        wave: {
          "0%, 100%": { transform: "scaleY(0.3)" },
          "50%": { transform: "scaleY(1)" },
        },
      },
      boxShadow: {
        card: "0 1px 3px 0 rgb(0 0 0 / 0.06), 0 1px 2px -1px rgb(0 0 0 / 0.06)",
        "card-hover":
          "0 4px 6px -1px rgb(0 0 0 / 0.07), 0 2px 4px -2px rgb(0 0 0 / 0.07)",
        "card-active":
          "0 10px 15px -3px rgb(0 0 0 / 0.08), 0 4px 6px -4px rgb(0 0 0 / 0.08)",
      },
    },
  },
  plugins: [],
};
