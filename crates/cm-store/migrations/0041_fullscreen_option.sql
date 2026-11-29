-- Claude Code's fullscreen interface became a launch option that every account has unless it
-- turns it off, so accounts from before it get its id once. Reading tidies the order.
UPDATE instances
SET claude_options = json_insert(claude_options, '$[#]', 'fullscreen')
WHERE NOT EXISTS (
  SELECT 1 FROM json_each(instances.claude_options) WHERE json_each.value = 'fullscreen'
);
