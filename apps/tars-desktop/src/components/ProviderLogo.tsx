import openaiLogo from '../assets/provider-logos/openai.svg';
import anthropicLogo from '../assets/provider-logos/anthropic.svg';
import claudeLogo from '../assets/provider-logos/claude.png';
import geminiLogo from '../assets/provider-logos/gemini.svg';
import deepseekLogo from '../assets/provider-logos/deepseek.svg';
import braveLogo from '../assets/provider-logos/brave.svg';
import elevenlabsLogo from '../assets/provider-logos/elevenlabs.svg';
import groqLogo from '../assets/provider-logos/groq.svg';
import mistralLogo from '../assets/provider-logos/mistral.svg';
import xaiLogo from '../assets/provider-logos/xai.svg';
import openrouterLogo from '../assets/provider-logos/openrouter.svg';
import perplexityLogo from '../assets/provider-logos/perplexity.svg';
import agentmailLogo from '../assets/provider-logos/agentmail.png';
import alchemyLogo from '../assets/provider-logos/alchemy.svg';
import arbiscanLogo from '../assets/provider-logos/arbiscan.png';
import basescanLogo from '../assets/provider-logos/basescan.png';
import blockscoutLogo from '../assets/provider-logos/blockscout.png';
import cerebrasLogo from '../assets/provider-logos/cerebras.svg';
import cloudflareLogo from '../assets/provider-logos/cloudflare.svg';
import etherscanLogo from '../assets/provider-logos/etherscan.png';
import golfcourseapiLogo from '../assets/provider-logos/golfcourseapi.png';
import opencageLogo from '../assets/provider-logos/opencage.svg';
import openseaLogo from '../assets/provider-logos/opensea.svg';
import optimisticEtherscanLogo from '../assets/provider-logos/optimistic_etherscan.png';
import pinataLogo from '../assets/provider-logos/pinata.png';
import resendLogo from '../assets/provider-logos/resend.svg';
import stripeLogo from '../assets/provider-logos/stripe.svg';
import togetherLogo from '../assets/provider-logos/together_ai.svg';
import uprockLogo from '../assets/provider-logos/uprock.png';
import usptoLogo from '../assets/provider-logos/uspto.png';

// Maps tars_providers::ProviderId string values (keep in sync with
// `ProviderId::as_str`) and env2op provider slugs (the `provider:` tag on
// 1Password items, for services TARS lists but can't validate) to bundled
// brand marks. Sources: LobeHub icons (MIT), Simple Icons (CC0, with their
// brand colour), and otherwise each service's own site icon.
const PROVIDER_LOGOS: Record<string, string> = {
  openai: openaiLogo,
  anthropic: anthropicLogo,
  claude: claudeLogo,
  gemini: geminiLogo,
  deepseek: deepseekLogo,
  'brave-search': braveLogo,
  elevenlabs: elevenlabsLogo,
  groq: groqLogo,
  mistral: mistralLogo,
  xai: xaiLogo,
  openrouter: openrouterLogo,
  perplexity: perplexityLogo,
  // env2op provider slugs
  agentmail: agentmailLogo,
  alchemy: alchemyLogo,
  arbiscan: arbiscanLogo,
  basescan: basescanLogo,
  blockscout: blockscoutLogo,
  cerebras: cerebrasLogo,
  cloudflare: cloudflareLogo,
  etherscan: etherscanLogo,
  golfcourseapi: golfcourseapiLogo,
  opencage: opencageLogo,
  opensea: openseaLogo,
  optimistic_etherscan: optimisticEtherscanLogo,
  pinata: pinataLogo,
  resend: resendLogo,
  stripe: stripeLogo,
  together_ai: togetherLogo,
  uprock: uprockLogo,
  uspto: usptoLogo,
};

export interface ProviderLogoProps {
  providerId: string;
  providerName: string;
  className?: string;
}

export function ProviderLogo({ providerId, providerName, className }: ProviderLogoProps) {
  const src = PROVIDER_LOGOS[providerId];
  if (!src) {
    // Fallback for unknown providers: first-letter badge so the header layout
    // stays consistent rather than collapsing when a new provider ships
    // before its logo is bundled.
    return (
      <div
        className={`flex items-center justify-center rounded bg-muted text-xs font-semibold text-muted-foreground ${className ?? ''}`}
        aria-hidden="true"
      >
        {providerName.charAt(0).toUpperCase()}
      </div>
    );
  }
  return <img src={src} alt="" aria-hidden="true" className={className} draggable={false} />;
}
