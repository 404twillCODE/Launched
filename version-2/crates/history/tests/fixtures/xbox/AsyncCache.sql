CREATE TABLE AsyncCache(scope TEXT NOT NULL, scopeVersion INTEGER NOT NULL, key TEXT NOT NULL, value TEXT, PRIMARY KEY(scope, scopeVersion, key));
INSERT INTO AsyncCache VALUES('user_profile',1,'me','{"xuid":"2000","gamertag":"Fixture"}');
INSERT INTO AsyncCache VALUES('achievements',1,'userStats_2000_111','[{"name":"MinutesPlayed","value":"90","xuid":"2000"},{"name":"Wins","value":"3"}]');
INSERT INTO AsyncCache VALUES('achievements',1,'userStats_2000_222','[{"name":"Wins","value":"4"}]');
INSERT INTO AsyncCache VALUES('achievements',1,'userStats_2000_333','');
INSERT INTO AsyncCache VALUES('achievements',1,'userStats_2000_444','[{"name":"MinutesPlayed"}]');
INSERT INTO AsyncCache VALUES('achievements',1,'userStats_3000_111','[{"name":"MinutesPlayed","value":"99999"}]');
INSERT INTO AsyncCache VALUES('achievements',1,'titleInfo_2000_111','{"name":"Sample Racer","titleId":"111"}');
INSERT INTO AsyncCache VALUES('product_summary',1,'9FIXTURE0001','{"type":1,"data":{"title":"Sample Racer: Store Name","StoreId":"9FIXTURE0001","alternateIds":[{"idType":"XBOXTITLEID","id":"111"},{"idType":"PACKAGEFAMILYNAME","id":"Fixture.SampleRacer_abc123"}]}}');
