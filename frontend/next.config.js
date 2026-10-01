/** @type {import('next').NextConfig} */
const nextConfig = {
  reactStrictMode: false,
  // Production builds drop console.log (224 of them, several inside 0.25-1 s polls, each one
  // serialised into WKWebView's console); errors and warnings stay.
  compiler: { removeConsole: { exclude: ['error', 'warn'] } },
  output: 'export',
  images: {
    unoptimized: true,
  },
  // Add basePath configuration
  basePath: '',
  assetPrefix: '/',

  // Add webpack configuration for Tauri
  webpack: (config, { isServer }) => {
    if (!isServer) {
      config.resolve.fallback = {
        ...config.resolve.fallback,
        fs: false,
        path: false,
        os: false,
      };
    }
    return config;
  },
}

module.exports = nextConfig
