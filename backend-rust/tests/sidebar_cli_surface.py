"""Static negative boundary checks paired with actual desktop_ai_live.py acceptance."""
from pathlib import Path
import re, unittest
src=Path(__file__).resolve().parents[1]/"src"
class Surface(unittest.TestCase):
    def test_private_route_and_registrations(self):
        agents=(src/"desktop_agents.rs").read_text()
        self.assertIn('"/api/desktop-ai/agents/chat"',agents)
        self.assertIn('"chat_selection"',agents)
        self.assertIn('"chat_capability"',agents)
        self.assertNotIn('"/api/ai/agents/chat"', ''.join(p.read_text() for p in src.glob("*.rs")))
    def test_no_generic_command_or_provider_downgrade(self):
        f=src/'desktop_cli_chat.rs'
        self.assertTrue(f.exists(),"dedicated native text-only adapter is missing")
        module=f.read_text()
        for forbidden in ['approved-by-default','--dangerously','chatgpt.com/backend-api','auth.json','reqwest::']:
            self.assertNotIn(forbidden,module)
if __name__=='__main__':unittest.main()
