import type { Language } from '@/ipc/types';

/** Where proxies mostly come out, by the names their time zones and lookups give them. */
const CITY_NAMES: Record<string, Record<Exclude<Language, 'en'>, string>> = {
  Amsterdam: { 'zh-TW': '阿姆斯特丹', 'zh-CN': '阿姆斯特丹', ja: 'アムステルダム' },
  Auckland: { 'zh-TW': '奧克蘭', 'zh-CN': '奥克兰', ja: 'オークランド' },
  Bangkok: { 'zh-TW': '曼谷', 'zh-CN': '曼谷', ja: 'バンコク' },
  Berlin: { 'zh-TW': '柏林', 'zh-CN': '柏林', ja: 'ベルリン' },
  Brussels: { 'zh-TW': '布魯塞爾', 'zh-CN': '布鲁塞尔', ja: 'ブリュッセル' },
  'Buenos Aires': { 'zh-TW': '布宜諾斯艾利斯', 'zh-CN': '布宜诺斯艾利斯', ja: 'ブエノスアイレス' },
  Chicago: { 'zh-TW': '芝加哥', 'zh-CN': '芝加哥', ja: 'シカゴ' },
  Copenhagen: { 'zh-TW': '哥本哈根', 'zh-CN': '哥本哈根', ja: 'コペンハーゲン' },
  Denver: { 'zh-TW': '丹佛', 'zh-CN': '丹佛', ja: 'デンバー' },
  Dubai: { 'zh-TW': '杜拜', 'zh-CN': '迪拜', ja: 'ドバイ' },
  Dublin: { 'zh-TW': '都柏林', 'zh-CN': '都柏林', ja: 'ダブリン' },
  Helsinki: { 'zh-TW': '赫爾辛基', 'zh-CN': '赫尔辛基', ja: 'ヘルシンキ' },
  'Ho Chi Minh': { 'zh-TW': '胡志明市', 'zh-CN': '胡志明市', ja: 'ホーチミン' },
  'Hong Kong': { 'zh-TW': '香港', 'zh-CN': '香港', ja: '香港' },
  Istanbul: { 'zh-TW': '伊斯坦堡', 'zh-CN': '伊斯坦布尔', ja: 'イスタンブール' },
  Jakarta: { 'zh-TW': '雅加達', 'zh-CN': '雅加达', ja: 'ジャカルタ' },
  Kolkata: { 'zh-TW': '加爾各答', 'zh-CN': '加尔各答', ja: 'コルカタ' },
  'Kuala Lumpur': { 'zh-TW': '吉隆坡', 'zh-CN': '吉隆坡', ja: 'クアラルンプール' },
  Kyiv: { 'zh-TW': '基輔', 'zh-CN': '基辅', ja: 'キーウ' },
  Lisbon: { 'zh-TW': '里斯本', 'zh-CN': '里斯本', ja: 'リスボン' },
  London: { 'zh-TW': '倫敦', 'zh-CN': '伦敦', ja: 'ロンドン' },
  'Los Angeles': { 'zh-TW': '洛杉磯', 'zh-CN': '洛杉矶', ja: 'ロサンゼルス' },
  Madrid: { 'zh-TW': '馬德里', 'zh-CN': '马德里', ja: 'マドリード' },
  Manila: { 'zh-TW': '馬尼拉', 'zh-CN': '马尼拉', ja: 'マニラ' },
  'Mexico City': { 'zh-TW': '墨西哥城', 'zh-CN': '墨西哥城', ja: 'メキシコシティ' },
  Moscow: { 'zh-TW': '莫斯科', 'zh-CN': '莫斯科', ja: 'モスクワ' },
  'New York': { 'zh-TW': '紐約', 'zh-CN': '纽约', ja: 'ニューヨーク' },
  Oslo: { 'zh-TW': '奧斯陸', 'zh-CN': '奥斯陆', ja: 'オスロ' },
  Paris: { 'zh-TW': '巴黎', 'zh-CN': '巴黎', ja: 'パリ' },
  Phoenix: { 'zh-TW': '鳳凰城', 'zh-CN': '凤凰城', ja: 'フェニックス' },
  Prague: { 'zh-TW': '布拉格', 'zh-CN': '布拉格', ja: 'プラハ' },
  Rome: { 'zh-TW': '羅馬', 'zh-CN': '罗马', ja: 'ローマ' },
  'San Francisco': { 'zh-TW': '舊金山', 'zh-CN': '旧金山', ja: 'サンフランシスコ' },
  Santiago: { 'zh-TW': '聖地牙哥', 'zh-CN': '圣地亚哥', ja: 'サンティアゴ' },
  'Sao Paulo': { 'zh-TW': '聖保羅', 'zh-CN': '圣保罗', ja: 'サンパウロ' },
  Seattle: { 'zh-TW': '西雅圖', 'zh-CN': '西雅图', ja: 'シアトル' },
  Seoul: { 'zh-TW': '首爾', 'zh-CN': '首尔', ja: 'ソウル' },
  Shanghai: { 'zh-TW': '上海', 'zh-CN': '上海', ja: '上海' },
  Singapore: { 'zh-TW': '新加坡', 'zh-CN': '新加坡', ja: 'シンガポール' },
  Stockholm: { 'zh-TW': '斯德哥爾摩', 'zh-CN': '斯德哥尔摩', ja: 'ストックホルム' },
  Sydney: { 'zh-TW': '雪梨', 'zh-CN': '悉尼', ja: 'シドニー' },
  Taipei: { 'zh-TW': '台北', 'zh-CN': '台北', ja: '台北' },
  Tokyo: { 'zh-TW': '東京', 'zh-CN': '东京', ja: '東京' },
  Toronto: { 'zh-TW': '多倫多', 'zh-CN': '多伦多', ja: 'トロント' },
  Vancouver: { 'zh-TW': '溫哥華', 'zh-CN': '温哥华', ja: 'バンクーバー' },
  Vienna: { 'zh-TW': '維也納', 'zh-CN': '维也纳', ja: 'ウィーン' },
  Warsaw: { 'zh-TW': '華沙', 'zh-CN': '华沙', ja: 'ワルシャワ' },
  Zurich: { 'zh-TW': '蘇黎世', 'zh-CN': '苏黎世', ja: 'チューリッヒ' },
};

/** A city in the interface's language, or as it came when nobody wrote it down here. */
export function cityLabel(city: string, language: string): string {
  const names: Partial<Record<string, string>> | undefined = CITY_NAMES[city];
  return names?.[language] ?? city;
}

/**
 * The city a time zone is named after, to stand in a sentence: "New York". A name left in
 * Latin letters brings the spaces that keep it apart from the characters around it.
 */
export function timezoneCity(timezone: string, language: string): string {
  const city = timezone.slice(timezone.lastIndexOf('/') + 1).replaceAll('_', ' ');
  const label = cityLabel(city, language);
  return label === city && language !== 'en' ? ` ${city} ` : label;
}
