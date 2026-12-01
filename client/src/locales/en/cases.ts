// English, the source language. Keys start with `cases.`.
// Cases, what is in them, and one's collection. A tier is named by its colour; a finish by a
// word of its own, and one that has no word here yet is shown by its id (Collection.svelte).
export default {
  'cases.title': 'Your collection',
  'cases.waiting_one': '{count} case to open',
  'cases.waiting_other': '{count} cases to open',

  // Cases, and how they are earned.
  'cases.held_one': '{count} case to open',
  'cases.held_other': '{count} cases to open',
  'cases.heldNone': 'No case to open',
  'cases.earn_one': 'Every minute in a voice channel with someone else earns a case, at most {daily} a day.',
  'cases.earn_other': 'Every {count} minutes in a voice channel with someone else earn a case, at most {daily} a day.',
  'cases.earnPlain': 'Time in a voice channel with someone else earns cases.',
  'cases.today': 'Earned today: {today} of {daily}.',
  'cases.group.in': 'Members and everyone above earn cases. You are one of them.',
  'cases.group.out': 'Only members and everyone above earn cases. A moderator can make you a member.',
  'cases.timer.running': 'Next case in {time}.',
  'cases.timer.paused': 'Next case in {time}. The clock runs while you are in voice with someone else.',
  'cases.timer.done': 'Every case for today is earned. More tomorrow.',
  'cases.off': 'Cases are switched off on this server. Nothing is earned or opened. What you have stays yours, to wear or to discard.',

  // Opening one.
  'cases.open': 'Open a case',
  'cases.openAnother': 'Open another case',
  'cases.asking': 'Opening…',
  'cases.wear': 'Put it on your card',
  'cases.takeOff': 'Take it off your card',
  'cases.onCard': 'It is on your card.',
  'cases.wonSaid': 'The case held: {tier}, {finish}.',
  'cases.refused.none': 'You have no case to open.',
  'cases.refused.full': 'Your collection is full: it holds {max} items. Discard one before you open a case.',
  'cases.refused.off': 'Cases are switched off on this server.',
  'cases.refused.other': 'The server did not open the case. It is still yours.',
  'cases.refused.silent': 'The server has not answered. If the case was opened, what was in it is in your collection.',
  'cases.odds.title': 'Of 100 cases:',
  'cases.how.title': 'How cases are earned',
  'cases.odds.of': '{n} in 100 cases hold this tier.',

  // An item.
  'cases.item.about': '{finish}, pattern {pattern}, heat {heat}.',
  'cases.item.short': 'No. {pattern} · {heat}',
  'cases.item.worn': 'On your card',
  'cases.item.said': '{tier}, {finish}, pattern {pattern}, heat {heat}',
  'cases.item.saidWorn': '{tier}, {finish}, pattern {pattern}, heat {heat}, on your card',

  // The shelf.
  'cases.items.title': 'Your items: {count}',
  'cases.items.titleOf': 'Your items: {count} of {max}',
  'cases.items.none': 'Nothing here yet. What a case holds is kept here.',
  'cases.items.hint': 'Choose an item to look at it, to wear it or to discard it.',
  'cases.items.show': 'Which tier to show',
  'cases.items.all': 'Every tier',
  'cases.items.order': 'Order',
  'cases.items.newest': 'Newest first',
  'cases.items.rarest': 'Rarest first',
  'cases.picked.label': 'The item you chose',
  'cases.discard': 'Discard…',
  'cases.discard.ask': 'Discard this item for good? This cannot be undone.',
  'cases.discard.do': 'Discard it',
  'cases.discard.keep': 'Keep it',

  // One's own card.
  'cases.card.title': 'Your card, as others see it',
  'cases.card.plain': 'The picture is made from your identity key. An item you wear takes its place.',
  'cases.card.wearing': 'You wear an item. Everyone on this server sees it on your card.',
  'cases.card.picture': 'Your card shows the card picture from your profile.',
  'cases.card.covered': 'Your card shows the card picture from your profile, in place of the item you wear. Remove the picture in the settings to show the item.',

  // Being told.
  'cases.news.time_one': 'You earned a case.',
  'cases.news.time_other': 'You earned {count} cases.',
  'cases.news.gift_one': 'You were given a case.',
  'cases.news.gift_other': 'You were given {count} cases.',
  'cases.news.timeOn_one': 'You earned a case on {server}.',
  'cases.news.timeOn_other': 'You earned {count} cases on {server}.',
  'cases.news.giftOn_one': 'You were given a case on {server}.',
  'cases.news.giftOn_other': 'You were given {count} cases on {server}.',
  'cases.news.show': 'Show collection',

  // The owner gives cases away.
  'cases.gift.to': 'Member',
  'cases.gift.choose': 'Choose a member',
  'cases.gift.count': 'Cases (1 to {most})',
  'cases.gift.give_one': 'Give {count} case',
  'cases.gift.give_other': 'Give {count} cases',
  'cases.gift.giveNone': 'Give cases',
  'cases.gift.given_one': '{name} was sent {count} case and is told so.',
  'cases.gift.given_other': '{name} was sent {count} cases and is told so.',
  'cases.gift.note': 'A gift is on top of what someone earns in a day. It is written to the audit log.',
  'cases.gift.off': 'Cases are switched off. Switch them on to give some.',

  // Tiers, the commonest first. A tier is named by its colour.
  'cases.tier.grey': 'Grey',
  'cases.tier.green': 'Green',
  'cases.tier.blue': 'Blue',
  'cases.tier.purple': 'Purple',
  'cases.tier.gold': 'Gold',

  // Finishes, by their id in lib/skin.ts.
  'cases.finish.ash': 'Ash',
  'cases.finish.blocks': 'Blocks',
  'cases.finish.smoke': 'Smoke',
  'cases.finish.camo': 'Camouflage',
  'cases.finish.marble': 'Marble',
  'cases.finish.scales': 'Scales',
  'cases.finish.flames': 'Flames',
  'cases.finish.ember': 'Ember',
  'cases.finish.haze': 'Haze',
  'cases.finish.tempered': 'Tempered steel',
  'cases.finish.ribbons': 'Ribbons',
  'cases.finish.nebula': 'Nebula',
  'cases.finish.crystal': 'Crystal',
  'cases.finish.eclipse': 'Eclipse',
  'cases.finish.meteors': 'Meteors',
  'cases.finish.sunrise': 'Sunrise',
  'cases.finish.liquid metal': 'Liquid metal',
} as const;
