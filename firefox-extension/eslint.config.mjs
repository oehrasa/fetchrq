export default [
  {
    files: ["**/*.js"],
    languageOptions: {
      ecmaVersion: 2022,
      sourceType: "script",
      globals: {
        browser: "readonly",
        console: "readonly",
        document: "readonly",
        window: "readonly",
        setTimeout: "readonly",
        clearTimeout: "readonly",
        fetch: "readonly",
        URL: "readonly",
        DOMParser: "readonly",
        Promise: "readonly",
        module: "writable",
        require: "readonly",
      },
    },
    rules: {
      "no-unused-vars": ["warn", { caughtErrors: "none" }],
      "no-undef": "error",
      "no-constant-condition": "warn",
    },
  },
  {
    // Defined in checksum-utils.js, loaded before background.js by the manifest.
    files: ["background.js"],
    languageOptions: {
      globals: { extractChecksum: "readonly" },
    },
  },
];
