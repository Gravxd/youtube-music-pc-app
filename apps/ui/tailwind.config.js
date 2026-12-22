/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      fontFamily: {
        brand: ['"Plus Jakarta Sans Variable"', '"Inter Variable"', '"Segoe UI"', "system-ui", "sans-serif"],
        sans: ['"Inter Variable"', '"Segoe UI"', "system-ui", "sans-serif"],
      },
      colors: {
        surface: {
          0: "#030303",
          1: "#0a0a0a",
          2: "#161616",
          3: "#242424",
        },
        accent: {
          DEFAULT: "rgb(var(--ytm-accent-rgb, 255 0 51) / <alpha-value>)",
          soft: "rgb(var(--ytm-accent-rgb, 255 0 51) / 0.14)",
        },
      },
    },
  },
  plugins: [],
};
